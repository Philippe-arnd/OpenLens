//! The project settings page (#219): every action of `openlens-cli init`,
//! `delete-project`, `verify` and `export`, from the browser. A project
//! has no time zone (D-137): each reader's browser picks theirs.
//! Changes are admin-only (the access layer refuses other POSTs under /p/).

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use openlens_engine::commands::alerts::{self, ProjectInput};
use openlens_engine::commands::uptime;
use openlens_engine::commands::{Caller, Command, Error};
use openlens_engine::slo::views;

use crate::AppState;
use crate::web::html_page;

mod environments_form;
pub(crate) use environments_form::environments;
mod setup_page;
pub(crate) use setup_page::{app_url as setup_app_url, page as setup_page};

fn oops(msg: &str) -> Response {
    html_page(
        StatusCode::BAD_REQUEST,
        openlens_ui::message("Can't do that", msg),
    )
}

/// The page shown when a setting cannot be read: it would look unset, and
/// saving the form would then clear it.
fn unread(err: &impl std::fmt::Display) -> Response {
    html_page(
        StatusCode::SERVICE_UNAVAILABLE,
        openlens_ui::message("The settings could not be read now", &err.to_string()),
    )
}

fn project_input(id: &str) -> ProjectInput {
    ProjectInput {
        project: id.to_owned(),
    }
}

async fn load(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    let meta = state.meta.clone();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || meta.project(&id))
        .await
        .ok()?
        .ok()?
}

#[derive(Deserialize, Default)]
pub(crate) struct Notice {
    #[serde(default)]
    done: Option<String>,
    /// *Environments*: the host whose past events a dry run counts (#484).
    #[serde(default)]
    relabel: Option<String>,
    #[serde(default)]
    days: Option<String>,
    /// *Environments*: the allow-list a preview counts (#485).
    #[serde(default)]
    allow: Option<String>,
    /// *Data*: `?confirm=delete` opens the deletion's dialog (#545);
    /// *Install*: `?confirm=rotate`, the capture key's (#681).
    #[serde(default)]
    confirm: Option<String>,
    /// *Sharing*: `?confirm=revoke&item=<id>`, that link's (#681).
    #[serde(default)]
    item: Option<String>,
    /// *Alerts*: an add just refused, never from the query (#1028 B2).
    #[serde(skip)]
    failed: Option<openlens_ui::ChannelAddFailed>,
}

/// The days of a re-labelling form: empty is the default, anything not a
/// number is refused by the engine's check.
fn form_days(raw: Option<&str>) -> Option<i64> {
    match raw.map(str::trim) {
        None | Some("") => None,
        Some(d) => Some(d.parse().unwrap_or(0)),
    }
}

/// `GET /p/{id}/settings`: the *General* tab.
pub(crate) async fn page(
    viewer: crate::access::Signed,
    state: State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    nq: Query<Notice>,
) -> Response {
    page_at(
        viewer,
        state,
        headers,
        id,
        nq,
        openlens_ui::SettingsTab::General,
        openlens_ui::FormErrors::new(),
    )
    .await
}

/// `GET /p/{id}/settings/{install|alerts|sharing|data}` (#438).
pub(crate) async fn tab_page(
    viewer: crate::access::Signed,
    state: State<AppState>,
    headers: HeaderMap,
    Path((id, slug)): Path<(String, String)>,
    nq: Query<Notice>,
) -> Response {
    let Some(tab) = openlens_ui::SettingsTab::from_slug(&slug) else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such settings tab."),
        );
    };
    page_at(
        viewer,
        state,
        headers,
        id,
        nq,
        tab,
        openlens_ui::FormErrors::new(),
    )
    .await
}

/// `GET /p/{id}/settings/alerts`.
pub(crate) async fn alerts_page(
    viewer: crate::access::Signed,
    state: State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    nq: Query<Notice>,
) -> Response {
    page_at(
        viewer,
        state,
        headers,
        id,
        nq,
        openlens_ui::SettingsTab::Alerts,
        openlens_ui::FormErrors::new(),
    )
    .await
}

/// `GET /p/{id}/settings/environments` (#410).
pub(crate) async fn environments_page(
    viewer: crate::access::Signed,
    state: State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    nq: Query<Notice>,
) -> Response {
    page_at(
        viewer,
        state,
        headers,
        id,
        nq,
        openlens_ui::SettingsTab::Environments,
        openlens_ui::FormErrors::new(),
    )
    .await
}

/// The *Alerts* tab after a refused *Add a channel* (#1028 B2): a 400,
/// the add dialog open with the error and what was typed.
pub(crate) async fn alerts_failed(
    state: AppState,
    headers: HeaderMap,
    id: String,
    failed: openlens_ui::ChannelAddFailed,
) -> Response {
    let Some(viewer) = crate::auth::viewer(&state, &headers) else {
        return crate::web::to_login();
    };
    let errors = failed.errors.clone();
    let nq = Notice {
        failed: Some(failed),
        ..Notice::default()
    };
    page_at(
        crate::access::Signed(viewer),
        State(state),
        headers,
        id,
        Query(nq),
        openlens_ui::SettingsTab::Alerts,
        errors,
    )
    .await
}

/// A settings tab after its form was refused (v3 B6): a 400, the form's
/// dialog open with `errors` and the values they keep.
pub(crate) async fn tab_failed(
    state: AppState,
    headers: HeaderMap,
    id: String,
    tab: openlens_ui::SettingsTab,
    errors: openlens_ui::FormErrors,
) -> Response {
    let Some(viewer) = crate::auth::viewer(&state, &headers) else {
        return crate::web::to_login();
    };
    page_at(
        crate::access::Signed(viewer),
        State(state),
        headers,
        id,
        Query(Notice::default()),
        tab,
        errors,
    )
    .await
}

/// A settings tab; with `errors`, the form just posted failed: the page
/// comes back as a 400 with each error tied to its field (#683).
async fn page_at(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    id: String,
    Query(nq): Query<Notice>,
    tab: openlens_ui::SettingsTab,
    errors: openlens_ui::FormErrors,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    // Times on the page follow the reader (D-137), not the project.
    let zone = crate::auth::tz_for(&state, &headers);
    let app_url = match state.meta.project_setting(&p.id, "app_url") {
        Ok(u) => u,
        Err(e) => return unread(&e),
    };
    let map_version = match state.meta.feature_map(&p.id) {
        Ok(m) => m.map(|(v, _)| v),
        Err(e) => return unread(&e),
    };
    let shares = if tab == openlens_ui::SettingsTab::Sharing {
        state.meta.share_links(&p.id)
    } else {
        Ok(Vec::new())
    };
    let shares = match shares {
        Ok(l) => l,
        Err(e) => return unread(&e),
    };
    let detected = crate::icon::detected_origin(&state, &p.id).await;
    let counts = openlens_engine::reads::day_counts(&state.query, &p.id).await;
    let mut checks = vec![(
        "Events",
        counts.events,
        "add the script tag or an SDK to the app",
    )];
    // Nobody is named on purpose there (#1236, D-332): a 0 is no gap.
    let anonymous = counts.anonymous > 0;
    if anonymous {
        checks.push((
            "Events of people signed in, measured anonymously",
            counts.anonymous,
            "",
        ));
    }
    let people = [
        (
            "Logins (identify)",
            counts.identified,
            "call identify(id, { role }) after sign-in",
        ),
        (
            "Events with a role",
            counts.with_role,
            "pass the user's role to identify",
        ),
    ];
    checks.extend(people.into_iter().filter(|(_, n, _)| !anonymous || *n > 0));
    checks.push((
        "Releases",
        counts.releases,
        "set data-release (or release) to the app's version",
    ));
    // The latest releases, suggested on the share-link form (#403).
    let releases: Vec<String> = openlens_engine::filter_options(
        &state.query,
        &p.id,
        &crate::api::FilterQuery::default().filters(&zone),
        None,
    )
    .await
    .map(|b| b.newest_releases.into_iter().map(|r| r.release).collect())
    .unwrap_or_default();
    let yesterday = {
        let now = chrono::Utc::now() - chrono::Duration::days(1);
        now.format("%Y-%m-%d").to_string()
    };
    let notice = match nq.done.as_deref() {
        Some("saved") => Some("Saved."),
        Some("rotated") => Some("New capture key: update every app that sends events."),
        Some("created") => Some("Project created. Add the snippet below to the app."),
        Some("alerts") => Some("Alert settings saved."),
        Some("environments") => {
            Some("Saved. Rules and aliases apply to events received from now on.")
        }
        Some("relabelled") => Some(
            "Saved, and the past events re-classified. Boards follow at once; closed days are rolled up again within minutes.",
        ),
        Some("allow") => Some("Allowed hosts saved."),
        Some("status") => Some("Status page saved."),
        Some("test") => Some("Test alert sent: check every channel."),
        Some("test-none") => {
            Some("No channel is set: add an email (SMTP), a webhook or an ntfy topic.")
        }
        Some(other) => crate::alert_channels::notice(other),
        None => None,
    };
    let env_tab = tab == openlens_ui::SettingsTab::Environments;
    let (environments, allow) = if env_tab {
        let pe = match crate::environments::read(&state, &p.id) {
            Ok(pe) => pe,
            Err(e) => return unread(&e),
        };
        if !pe.seeded {
            crate::environments::spawn_seed(&state, &p.id);
        }
        let e = openlens_engine::environments::environments(&state.query, &p.id, &pe.rules);
        let allow = crate::allowlist::report(&state, &p.id, &pe.rules.allow);
        (e.await.ok(), Some(allow))
    } else {
        (None, None)
    };
    let allow_preview = match nq.allow.as_deref() {
        Some(hosts) if viewer.can_wire() && env_tab => {
            crate::allowlist::tab_preview(&state, &p.id, Some(hosts)).await
        }
        _ => None,
    };
    // The dry run of a re-labelling (#484), for admins: the page shows the
    // moves, then a confirm button posts the rewrite.
    let relabel = match nq.relabel.as_deref() {
        Some(host) if viewer.can_wire() && tab == openlens_ui::SettingsTab::Environments => {
            let req = crate::environments::RelabelRequest {
                host: host.to_owned(),
                days: form_days(nq.days.as_deref()),
                dry_run: true,
            };
            let (st, pid) = (state.clone(), p.id.clone());
            Some(
                match tokio::task::spawn_blocking(move || {
                    crate::environments::relabel(&st, &pid, &req)
                })
                .await
                {
                    Ok(Ok(r)) => Ok(r),
                    Ok(Err((_, msg))) => Err(msg),
                    Err(_) => Err("The events could not be counted.".to_owned()),
                },
            )
        }
        _ => None,
    };
    let host = crate::public_url(&headers);
    let status_page = if tab == openlens_ui::SettingsTab::Sharing {
        crate::status_page::card(&state, &p, &host, viewer.admin).await
    } else {
        None
    };
    let a = match alerts::GetSettings::run(&state, &Caller::default(), project_input(&p.id)).await {
        Ok(a) => a,
        Err(e) => {
            let title = "The settings could not be read now";
            let page = (StatusCode::SERVICE_UNAVAILABLE, title);
            return crate::documents::failed_page(&state, &p.id, page, &e);
        }
    };
    let channels = if tab == openlens_ui::SettingsTab::Alerts {
        // `?confirm=remove&item=<id>`: a channel's removal dialog (#681).
        let pending = openlens_ui::Pending::parse(nq.confirm.as_deref(), nq.item.as_deref());
        crate::alert_channels::project_card(
            &state,
            &headers,
            &p.id,
            viewer.admin,
            pending.as_ref(),
            nq.failed.as_ref(),
        )
        .await
    } else {
        None
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let status = if errors.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    html_page(
        status,
        openlens_ui::project_settings(
            &info,
            &openlens_ui::SettingsView {
                tab,
                timezone: &zone,
                app_url: app_url.as_deref(),
                detected_url: detected.as_deref(),
                host: &host,
                checks: &checks,
                map_version,
                admin: viewer.admin,
                notice,
                yesterday: &yesterday,
                shares,
                releases: &releases,
                environments,
                relabel,
                allow,
                allow_preview,
                status_page,
                confirm: openlens_ui::Confirm::parse(nq.confirm.as_deref()),
                errors,
                pending: openlens_ui::Pending::parse(nq.confirm.as_deref(), nq.item.as_deref()),
                setup: setup_steps(&state, &p.id),
                alerts: {
                    openlens_ui::AlertsView {
                        down: a.down,
                        down_wait: a.down_wait,
                        cert: a.cert,
                        budget_spent: a.budget_spent,
                        stopped: openlens_engine::rules::upgrade::to_review(&state.meta, &p.id),
                        quiet: a.quiet,
                        health_detected: alerts::health::is_unset(&a.health_path)
                            .then(|| alerts::health::probe_path(&state.meta, &p.id, &a))
                            .filter(|d| d != "/"),
                        health_path: a.health_path,
                        email: a.email,
                        smtp: crate::digest::login_mail().is_some(),
                        channels,
                    }
                },
            },
        ),
    )
}

/// The setup steps of a project (#403): its checklist in `setup.status`
/// (#799), the single source shared with `verify` and `onboarding`.
pub(crate) fn setup_steps(state: &AppState, project: &str) -> Vec<openlens_ui::SetupStep> {
    match openlens_engine::commands::setup::project_setup(state, project) {
        Ok(Some(s)) => openlens_ui::project_setup_steps(&s),
        _ => Vec::new(),
    }
}

/// Required setup steps (done, total) (#403; the status strip, #614),
/// then every step (done, total) (the board header's chip, #1028 B6).
pub(crate) fn setup_count(state: &AppState, project: &str) -> ((usize, usize), (usize, usize)) {
    match openlens_engine::commands::setup::project_setup(state, project) {
        Ok(Some(s)) => (
            (s.done, s.total),
            (s.steps.iter().filter(|st| st.done).count(), s.steps.len()),
        ),
        _ => ((0, 0), (0, 0)),
    }
}

/// The app address's host is production (#799, point 7a): its rule and
/// the re-labelling of its past events, in the background (the rewrite
/// reads 30 days of files).
fn classify_app_host(state: &AppState, headers: &HeaderMap, id: &str, origin: String) {
    let (st, pid, h) = (state.clone(), id.to_owned(), headers.clone());
    tokio::task::spawn_blocking(move || {
        match crate::environments::classify_app_host(&st, &pid, &origin) {
            Some(Ok(r)) => crate::environments::audit_relabel(&st, &h, &pid, &r),
            Some(Err(err)) => {
                tracing::warn!(project = %pid, %err, "environments: app address host not classified")
            }
            None => {}
        }
    });
}

#[derive(Deserialize)]
pub(crate) struct SaveForm {
    name: String,
    #[serde(default)]
    app_url: String,
}

/// `POST /p/{id}/settings`: name and app address. A `timezone` field (an
/// older form) is ignored: projects own no zone (D-137).
pub(crate) async fn save(
    _: crate::access::ProjectWrite,
    viewer: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<SaveForm>,
) -> Response {
    // A failed save comes back as the tab, each error on its field, with
    // what was typed (#683); both field checks run, so both show at once.
    let typed = openlens_ui::FormErrors::new()
        .keep("project-name", &f.name)
        .keep("project-url", &f.app_url);
    let mut errors = typed.clone();
    let url = f.app_url.trim().to_owned();
    let app_url = if url.is_empty() {
        String::new()
    } else {
        match crate::icon::origin(&url) {
            Some(o) => o,
            None => {
                errors = errors.with_field(
                    "project-url",
                    "The app address must start with https:// (or http://).",
                );
                String::new()
            }
        }
    };
    let general = |errors| {
        page_at(
            viewer,
            State(state.clone()),
            headers.clone(),
            id.clone(),
            Query(Notice::default()),
            openlens_ui::SettingsTab::General,
            errors,
        )
    };
    if !errors.is_empty() {
        return general(errors).await;
    }
    let origin = app_url.clone();
    let (st, pid, name) = (state.clone(), id.clone(), f.name.clone());
    let res = tokio::task::spawn_blocking(move || {
        let (m, id) = (&st.meta, pid);
        if !m.rename_project(&id, &name)? {
            return Ok(None);
        }
        let before = m.project_setting(&id, "app_url")?.unwrap_or_default();
        let changed = before != app_url;
        if changed {
            m.set_project_setting(&id, "app_url", &app_url)?;
            crate::icon::forget(&st, &id);
        }
        Ok::<_, openlens_meta::MetaError>(Some((id, changed && !app_url.is_empty())))
    })
    .await;
    match res {
        Ok(Ok(Some((id, address_set)))) => {
            if address_set {
                classify_app_host(&state, &headers, &id, origin);
            }
            crate::privacy::audit(
                &state,
                &headers,
                Some(&id),
                "project.update",
                "name, app address",
            );
            Redirect::to(&format!("/p/{id}/settings?done=saved")).into_response()
        }
        Ok(Ok(None)) => html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        ),
        Ok(Err(openlens_meta::MetaError::Invalid(m))) if m.starts_with("project name") => {
            general(typed.with_field("project-name", m)).await
        }
        Ok(Err(e)) => general(typed.with_form(&e.to_string())).await,
        Err(_) => general(typed.with_form("Try again.")).await,
    }
}

#[derive(Deserialize)]
pub(crate) struct ConfirmForm {
    #[serde(default)]
    confirm: String,
}

/// `POST /p/{id}/settings/rotate-key`, once `rotate` is typed in its
/// dialog (#681).
pub(crate) async fn rotate(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    if !openlens_ui::Confirm::Rotate.typed(&f.confirm) {
        return oops("Type rotate in the confirmation: the old key stops working at once.");
    }
    let meta = state.meta.clone();
    let pid = id.clone();
    match tokio::task::spawn_blocking(move || meta.rotate_project_key(&pid)).await {
        Ok(Ok(Some(_))) => {
            crate::privacy::audit(&state, &headers, Some(&id), "project.rotate_key", "");
            Redirect::to(&format!("/p/{id}/settings/install?done=rotated")).into_response()
        }
        _ => oops("No such project."),
    }
}

/// `POST /p/{id}/settings/delete`: the id must be typed again.
pub(crate) async fn delete(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    // The name, as the page asks (the id, as `delete-project --confirm`, works too).
    let typed = f.confirm.trim();
    let Some(p) = load(&state, &id).await else {
        return oops("No such project.");
    };
    if typed.is_empty() || (typed != p.name && typed != p.id) {
        return oops("Type the project's name exactly to delete it.");
    }
    let st = state.clone();
    let pid = id.clone();
    match tokio::task::spawn_blocking(move || crate::purge::purge_project(&st, &pid)).await {
        Ok(Ok(_)) => {
            crate::privacy::audit(&state, &headers, Some(&id), "project.delete", "");
            Redirect::to("/projects").into_response()
        }
        Ok(Err(e)) => oops(&e),
        Err(_) => oops("Try again."),
    }
}

#[derive(Deserialize)]
pub(crate) struct ExportQuery {
    date: String,
}

/// `GET /p/{id}/export?date=YYYY-MM-DD`: one day as an NDJSON download
/// (admins: the export holds every event property).
pub(crate) async fn export(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return oops("No such project.");
    };
    let mut r = crate::api::export_day(&state, &p.id, &q.date).await;
    if r.status().is_success()
        && let Ok(v) = axum::http::HeaderValue::from_str(&format!(
            "attachment; filename=\"{}-{}.ndjson\"",
            p.id, q.date
        ))
    {
        r.headers_mut()
            .insert(axum::http::header::CONTENT_DISPOSITION, v);
    }
    r
}

#[derive(Deserialize)]
pub(crate) struct NewForm {
    name: String,
}

/// `POST /projects`: a new project (admins and App maintainers; it joins
/// the projects of a creator who sees only some, #860, D-134), then its
/// settings page. The UI uses *Connect an app* (#857); this form stays
/// for older pages. A `timezone` field (an older form) is ignored (D-137).
pub(crate) async fn create(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<NewForm>,
) -> Response {
    if !viewer.can_wire() {
        return crate::web::html_page(
            StatusCode::FORBIDDEN,
            openlens_ui::message(
                "Read-only",
                "Your role can look but not change things. Ask an admin to make you an App maintainer.",
            ),
        );
    }
    let creator = viewer.id.clone();
    let name = f.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 80 {
        return oops("The name must be 1-80 characters.");
    }
    let meta = state.meta.clone();
    match tokio::task::spawn_blocking(move || {
        let p = meta.create_project(&name, None)?;
        // It joins the projects of whoever has a list, an admin's too.
        meta.grant_project_to_user(&creator, &p.id)?;
        Ok::<_, openlens_meta::MetaError>(p.id)
    })
    .await
    {
        Ok(Ok(id)) => {
            crate::privacy::audit(&state, &headers, Some(&id), "project.create", "");
            Redirect::to(&format!("/p/{id}/settings/install?done=created")).into_response()
        }
        Ok(Err(_)) => oops("A project with that name already exists."),
        Err(_) => oops("Try again."),
    }
}

#[derive(Deserialize)]
pub(crate) struct AlertsForm {
    #[serde(default)]
    down: Option<String>,
    #[serde(default)]
    down_wait: Option<u32>,
    #[serde(default)]
    cert: Option<String>,
    #[serde(default)]
    budget_spent: Option<String>,
    #[serde(default)]
    quiet_start: String,
    #[serde(default)]
    quiet_end: String,
    #[serde(default)]
    health_path: String,
    #[serde(default)]
    email: Option<String>,
    /// What a page opened before the upgrade also sends.
    #[serde(flatten)]
    other: std::collections::HashMap<String, String>,
}

/// `POST /p/{id}/settings/alerts` (#256).
pub(crate) async fn alerts(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<AlertsForm>,
) -> Response {
    let path = f.health_path.trim();
    let a = alerts::Settings {
        down: f.down.as_deref() == Some("on"),
        down_wait: f.down_wait.unwrap_or(2),
        cert: f.cert.as_deref() == Some("on"),
        budget_spent: f.budget_spent.as_deref() == Some("on"),
        quiet: match (
            f.quiet_start.trim().parse::<u8>(),
            f.quiet_end.trim().parse::<u8>(),
        ) {
            (Ok(a), Ok(b)) => Some((a, b)),
            _ => None,
        },
        health_path: if path.is_empty() {
            "/".into()
        } else {
            path.to_owned()
        },
        email: f.email.as_deref() == Some("on"),
    };
    let input = alerts::SetSettingsInput {
        project: id.clone(),
        settings: a,
    };
    let half = f.quiet_start.trim().is_empty() != f.quiet_end.trim().is_empty();
    let done = match f.other.keys().find_map(|k| alerts::replaced(k)) {
        Some(why) => Err(Error::Invalid(why)),
        None if half => Err(Error::Invalid(
            "quiet hours need a start and an end, or neither".into(),
        )),
        None => alerts::SetSettings::run(&state, &Caller::default(), input).await,
    };
    match done {
        Ok(()) => {
            crate::privacy::audit(&state, &headers, Some(&id), "alerts.update", "");
            Redirect::to(&format!("/p/{id}/settings/alerts?done=alerts")).into_response()
        }
        Err(Error::NotFound) => oops("No such project."),
        // Refused (v3 B6): the dialog comes back open with what was typed,
        // kept as `alerts-<field>`.
        Err(e) => {
            let on = |x: &Option<String>| if x.as_deref() == Some("on") { "on" } else { "" };
            let wait = f.down_wait.map(|w| w.to_string()).unwrap_or_default();
            let errors = openlens_ui::FormErrors::form(&e.to_string())
                .keep("alerts-down", on(&f.down))
                .keep("alerts-down_wait", &wait)
                .keep("alerts-cert", on(&f.cert))
                .keep("alerts-budget_spent", on(&f.budget_spent))
                .keep("alerts-quiet_start", f.quiet_start.trim())
                .keep("alerts-quiet_end", f.quiet_end.trim())
                .keep("alerts-health_path", path)
                .keep("alerts-email", on(&f.email));
            tab_failed(state, headers, id, openlens_ui::SettingsTab::Alerts, errors).await
        }
    }
}

/// `POST /p/{id}/settings/alerts/test`: one message on every channel.
pub(crate) async fn alerts_test(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let sent = match alerts::Test::run(&state, &Caller::default(), project_input(&id)).await {
        Ok(sent) => sent,
        Err(Error::NotFound) => return oops("No such project."),
        Err(e) => return oops(&e.to_string()),
    };
    if sent.is_empty() {
        return Redirect::to(&format!("/p/{id}/settings/alerts?done=test-none")).into_response();
    }
    let failed: Vec<String> = sent
        .iter()
        .filter_map(|d| d.error.as_ref().map(|e| format!("{}: {e}", d.channel)))
        .collect();
    if failed.is_empty() {
        Redirect::to(&format!("/p/{id}/settings/alerts?done=test")).into_response()
    } else {
        oops(&format!("Not delivered: {}", failed.join("; ")))
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn when(t: i64, tz: &str) -> String {
    chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
        openlens_ui::local_time(&d.format("%Y-%m-%d %H:%M:%S").to_string(), tz, false)
    })
}

/// The query of the Uptime page: the page of incidents (#559).
#[derive(Debug, Deserialize)]
pub(crate) struct UptimeQuery {
    before: Option<i64>,
    /// The period of the response time chart (#1154).
    range: Option<String>,
}

/// `GET /p/{id}/uptime` (#256): with the last 90 days and every incident,
/// page by page (#559). `?confirm=remove&item=<slug>`: the dialog that
/// removes that job (#681).
pub(crate) async fn uptime(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<UptimeQuery>,
    Query(c): Query<crate::explore::ConfirmQuery>,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let tz = crate::auth::tz_for(&state, &headers);
    let u = match alerts::GetUptime::run(&state, &Caller::default(), project_input(&p.id)).await {
        Ok(u) => u,
        Err(e) => return oops(&e.to_string()),
    };
    let days_input = uptime::DaysInput {
        project: p.id.clone(),
        from: None,
        to: None,
        environment: None,
    };
    let days = match uptime::GetDays::run(&state, &Caller::default(), days_input).await {
        Ok(d) => d,
        Err(e) => return oops(&e.to_string()),
    };
    let clock = chrono::Utc::now();
    let production = openlens_engine::maintenance::PRODUCTION;
    let slots = match views::last_day(&state.meta, &p.id, production, clock) {
        Ok(s) => s,
        Err(e) => return oops(&e.to_string()),
    };
    let calendar = match views::calendar(&state.meta, &p.id, production, clock) {
        Ok(c) => c,
        Err(e) => return oops(&e.to_string()),
    };
    let range = views::range(q.range.as_deref());
    let response = match views::response_times(&state.meta, &p.id, production, range, clock) {
        Ok(r) => r,
        Err(e) => return oops(&e.to_string()),
    };
    let page_input = uptime::IncidentsInput {
        project: p.id.clone(),
        before: q.before,
        limit: None,
    };
    let page = match uptime::GetIncidents::run(&state, &Caller::default(), page_input).await {
        Ok(i) => i,
        Err(e) => return oops(&e.to_string()),
    };
    let left = |s: i64| (s > 0).then(|| openlens_engine::maintenance::length(s));
    let maintenance = openlens_ui::MaintenanceView {
        rows: openlens_engine::commands::maintenance::list(&state, &p.id, &tz, now())
            .into_iter()
            .map(|w| openlens_ui::MaintenanceRow {
                id: w.id,
                when: w.when,
                length: w.length,
                state: w.state.to_owned(),
                components: w.components.join(", "),
                text: w.text,
                announced: w.announced,
            })
            .collect(),
        admin: crate::auth::viewer(&state, &headers).is_some_and(|v| v.admin),
        tz: tz.clone(),
    };
    let view = openlens_ui::UptimeView {
        state: u.status.state,
        since: u.status.since.map(|t| when(t, &tz)),
        last_event: u.status.last_event.map(|t| when(t, &tz)),
        url: u.url,
        windows: u.windows,
        left_out: (
            left(u.maintenance_left_out.0),
            left(u.maintenance_left_out.1),
        ),
        maintenance,
        ms: u.ms,
        incidents: page
            .incidents
            .into_iter()
            .map(|i| {
                let end = i.end.map(|e| when(e, &tz));
                let cause = if i.planned {
                    format!("{} · during planned maintenance, not announced", i.cause)
                } else {
                    i.cause
                };
                (i.rule, when(i.start, &tz), end, i.minutes, cause)
            })
            .collect(),
        older: page.next,
        before: q.before,
        last: u
            .last
            .into_iter()
            .map(|c| (when(c.0, &tz), c.1, c.2, c.3, c.4))
            .collect(),
        slots,
        response: Some(response),
        calendar,
        tz: tz.clone(),
        days_avail: days.availability,
        days_measured: days.measured_seconds,
        days: days.days,
        notices: crate::announcements::section(&state, &p, &tz).await,
        availability: crate::slo::section(&state, &headers, &p).await,
        jobs: crate::check_ins::section(&state, &headers, &p, &tz, c.pending()).await,
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let mut r = html_page(StatusCode::OK, openlens_ui::uptime(&info, &view));
    // The refresh stays on the page of incidents being read (#1040) and
    // on the period chosen (#1154).
    let page_q = match (q.before, q.range.is_some()) {
        (Some(b), true) => format!("?range={range}&before={b}"),
        (Some(b), false) => format!("?before={b}"),
        (None, true) => format!("?range={range}"),
        (None, false) => String::new(),
    };
    if let Ok(v) = axum::http::HeaderValue::from_str(&format!("60;url=/p/{}/uptime{page_q}", p.id))
    {
        r.headers_mut().insert(axum::http::header::REFRESH, v);
    }
    r
}
