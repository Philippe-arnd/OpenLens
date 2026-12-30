//! The project settings page (#219): every action of `openlens-cli init`,
//! `delete-project`, `verify` and `export`, from the browser. A project
//! has no time zone (D-137): each reader's browser picks theirs.
//! Changes are admin-only (the access layer refuses other POSTs under /p/).

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use openlens_engine::commands::alerts::{self, ProjectInput};
use openlens_engine::commands::setup::GetArrivals;
use openlens_engine::commands::uptime;
use openlens_engine::commands::{Caller, Command, Error};
use openlens_engine::slo::views;

use crate::AppState;
use crate::web::html_page;

mod alerts_form;
pub(crate) use alerts_form::{alerts, alerts_test};
mod create;
pub(crate) use create::create;
mod data;
pub(crate) use data::{delete, erase_data, export, find_person};
mod environments_form;
pub(crate) use environments_form::environments;
mod general;
use general::classify_app_host;
pub(crate) use general::{icon, left, save};
mod install;
pub(crate) use install::rotate;
mod setup_page;
pub(crate) use setup_page::{app_url as setup_app_url, page as setup_page};
mod uptime_page;
pub(crate) use uptime_page::uptime;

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
    /// *Environments*: how many past events a rule just moved (#1422).
    #[serde(default)]
    moved: Option<u64>,
    /// *Environments*: the allow-list a preview counts (#485).
    #[serde(default)]
    allow: Option<String>,
    /// *Data*: `?confirm=delete` opens the deletion's dialog (#545);
    /// *Install*: `?confirm=rotate`, the capture key's (#681).
    #[serde(default)]
    confirm: Option<String>,
    /// *Sharing*: `?confirm=revoke&item=<id>`, that link's (#681);
    /// *Install*: `?confirm=rotate&item=deploy-hook`, the hook's.
    #[serde(default)]
    item: Option<String>,
    /// *Install*: how to connect an app (#1335).
    #[serde(default)]
    via: Option<String>,
    /// The line of the tab to open on its form (#1417).
    #[serde(default)]
    edit: Option<String>,
    /// *Alerts*: an add just refused, never from the query (#1028 B2).
    #[serde(skip)]
    failed: Option<openlens_ui::ChannelAddFailed>,
    /// *Sharing*: the link just made, never from the query (#1408).
    #[serde(skip)]
    made: Option<String>,
    /// *Install*: the deploy hook's URL just made, never from the query
    /// (#1369).
    #[serde(skip)]
    hook: Option<String>,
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

/// The *Alerts* tab after a refused form of a channel (#1028 B2): a 400,
/// that form open with the error and what was typed.
pub(crate) async fn alerts_failed(
    state: AppState,
    headers: HeaderMap,
    id: String,
    failed: openlens_ui::ChannelAddFailed,
) -> Response {
    let errors = failed.errors.clone();
    let nq = Notice {
        failed: Some(failed),
        ..Notice::default()
    };
    let tab = openlens_ui::SettingsTab::Alerts;
    tab_failed_at(state, headers, id, nq, tab, errors).await
}

/// The *Sharing* tab after a refused form of the status page: a 400, its
/// `line` open.
pub(crate) async fn sharing_failed(
    state: AppState,
    headers: HeaderMap,
    id: String,
    line: &str,
    errors: openlens_ui::FormErrors,
) -> Response {
    let nq = Notice {
        edit: Some(line.to_owned()),
        ..Notice::default()
    };
    let tab = openlens_ui::SettingsTab::Sharing;
    tab_failed_at(state, headers, id, nq, tab, errors).await
}

/// The *Install* tab after a refused GitHub connection: a 400, its line open.
pub(crate) async fn github_failed(
    state: AppState,
    headers: HeaderMap,
    id: String,
    errors: openlens_ui::FormErrors,
) -> Response {
    let nq = Notice {
        edit: Some(openlens_ui::GITHUB_LINE.to_owned()),
        ..Notice::default()
    };
    let tab = openlens_ui::SettingsTab::Install;
    tab_failed_at(state, headers, id, nq, tab, errors).await
}

/// The *Sharing* tab with the link just made, shown this once (#1408).
pub(crate) async fn link_made(
    state: AppState,
    headers: HeaderMap,
    id: String,
    url: String,
) -> Response {
    let Some(viewer) = crate::auth::viewer(&state, &headers) else {
        return crate::web::to_login();
    };
    let nq = Notice {
        made: Some(url),
        ..Notice::default()
    };
    page_at(
        crate::access::Signed(viewer),
        State(state),
        headers,
        id,
        Query(nq),
        openlens_ui::SettingsTab::Sharing,
        openlens_ui::FormErrors::new(),
    )
    .await
}

/// The *Install* tab with the deploy hook's URL just made, shown this once
/// (#1369).
pub(crate) async fn hook_made(
    viewer: crate::access::Signed,
    state: AppState,
    headers: HeaderMap,
    id: String,
    url: String,
) -> Response {
    let nq = Notice {
        hook: Some(url),
        ..Notice::default()
    };
    page_at(
        viewer,
        State(state),
        headers,
        id,
        Query(nq),
        openlens_ui::SettingsTab::Install,
        openlens_ui::FormErrors::new(),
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
    tab_failed_at(state, headers, id, Notice::default(), tab, errors).await
}

/// [`tab_failed`], with the line or the form of `nq` open.
async fn tab_failed_at(
    state: AppState,
    headers: HeaderMap,
    id: String,
    nq: Notice,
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
        Query(nq),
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
    // Each tab reads what it shows, and nothing of the others: a part that
    // cannot be read then stops the tabs that need it only.
    let sharing = tab == openlens_ui::SettingsTab::Sharing;
    let address = sharing || tab == openlens_ui::SettingsTab::General;
    let (app_url, detected) = if address {
        match state.meta.project_setting(&p.id, "app_url") {
            Ok(u) => (u, crate::icon::detected_origin(&state, &p.id).await),
            Err(e) => return unread(&e),
        }
    } else {
        (None, None)
    };
    let arrivals = if tab == openlens_ui::SettingsTab::Install {
        match GetArrivals::run(&state, &Caller::default(), project_input(&p.id)).await {
            Ok(a) => Some(a),
            Err(Error::Storage(e)) => return unread(&e),
            Err(e) => {
                tracing::warn!(project = %p.id, ?e, "what arrives was not read");
                None
            }
        }
    } else {
        None
    };
    let hook = if tab == openlens_ui::SettingsTab::Install {
        install::hook_since(&state, &p.id, &zone)
    } else {
        Ok(None)
    };
    let github = if tab == openlens_ui::SettingsTab::Install {
        match state.meta.project_setting(&p.id, "tickets_repo") {
            Ok(repo) => Some((
                repo.unwrap_or_default(),
                crate::tickets::token(&state).is_some(),
            )),
            Err(e) => return unread(&e),
        }
    } else {
        None
    };
    // What OpenLens sees (#1317): from the board that Home counted last.
    let home = if tab == openlens_ui::SettingsTab::Install {
        crate::boards::kept_default(&state, &p, Some(&zone))
            .await
            .board
    } else {
        None
    };
    let (shares, releases) = if sharing {
        match state.meta.share_links(&p.id) {
            Ok(l) => (l, latest_releases(&state, &p.id, &zone).await),
            Err(e) => return unread(&e),
        }
    } else {
        (Vec::new(), Vec::new())
    };
    let yesterday = {
        let now = chrono::Utc::now() - chrono::Duration::days(1);
        now.format("%Y-%m-%d").to_string()
    };
    let moved = nq.moved.map(environments_form::moved_words);
    let notice = match nq.done.as_deref() {
        Some("saved") => Some("Saved."),
        Some("github") => Some("GitHub settings saved."),
        Some("icon") => Some("OpenLens looks for the icon again. Reload the page in a moment."),
        Some("rotated") => {
            Some("The key is changed: give the new one to every app that sends events.")
        }
        Some("created") => {
            Some("Project created. Now connect the app: give the text below to your coding agent.")
        }
        Some("alerts") => Some("Alert settings saved."),
        Some("environments") => Some("Saved. It applies to the events received from now on."),
        Some("relabelled") => Some(
            moved
                .as_deref()
                .unwrap_or("Saved, and the events already sent moved too."),
        ),
        Some("allow") => Some("Allowed addresses saved."),
        Some("erased") => Some(
            "The collected data is erased. The project and what your team set up are still here.",
        ),
        Some("erased-s3") => Some(
            "The collected data is erased on this server. Its copy on S3 goes with the next copy, within the hour.",
        ),
        Some("status") => Some("Status page saved."),
        Some("test") => Some("The test was sent: check every channel."),
        Some("test-none") => {
            Some("Nothing was sent: no channel is set. Add one below, or set up email.")
        }
        Some(other) => crate::alert_channels::notice(other),
        None => None,
    };
    let env_tab = tab == openlens_ui::SettingsTab::Environments;
    let (environments, env_states, allow) = if env_tab {
        let pe = match crate::environments::read(&state, &p.id) {
            Ok(pe) => pe,
            Err(e) => return unread(&e),
        };
        if !pe.seeded {
            crate::environments::spawn_seed(&state, &p.id);
        }
        let e = openlens_engine::environments::environments(&state.query, &p.id, &pe.rules);
        let allow = crate::allowlist::report(&state, &p.id, &pe.rules.allow);
        let states = environments_form::states(&state, &p.id, &pe.rules).await;
        (e.await.ok(), states, Some(allow))
    } else {
        (None, Vec::new(), None)
    };
    let allow_preview = match nq.allow.as_deref() {
        Some(hosts) if viewer.can_wire() && env_tab => {
            crate::allowlist::tab_preview(&state, &p.id, Some(hosts)).await
        }
        _ => None,
    };
    // The dry run of a re-labelling (#484), for who may wire: the page shows the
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
    let status_page = if sharing {
        crate::status_page::card(&state, &p, &host, viewer.admin).await
    } else {
        None
    };
    let alerts = if tab == openlens_ui::SettingsTab::Alerts {
        match alerts_form::view(&state, &headers, &p.id, viewer.admin, &nq).await {
            Ok(a) => a,
            Err(e) => {
                let title = "The settings could not be read now";
                let page = (StatusCode::SERVICE_UNAVAILABLE, title);
                return crate::documents::failed_page(&state, &p.id, page, &e);
            }
        }
    } else {
        openlens_ui::AlertsView::default()
    };
    let counts = match tab {
        openlens_ui::SettingsTab::General => general::counts(&state, &p.id).await,
        _ => None,
    };
    // Each page has its own: a link form sent twice makes one link.
    let once = crate::cookieless::random_hex(16);
    let setup = if tab == openlens_ui::SettingsTab::General {
        setup_steps(&state, &p.id)
    } else {
        Vec::new()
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
                hook: openlens_ui::DeployHook {
                    since: hook.as_ref().ok().and_then(Option::as_deref),
                    unread: hook.is_err(),
                    made: nq.hook.as_deref(),
                },
                arrivals,
                via: openlens_ui::Via::parse(nq.via.as_deref()),
                home: home.as_ref().map(|(b, _)| b.as_ref()),
                github: github.as_ref().map(|(repo, token)| openlens_ui::Github {
                    repo,
                    token: *token,
                    // Every project shares the token (D-254).
                    admin: viewer.admin && viewer.projects.is_none(),
                }),
                admin: viewer.admin,
                wire: viewer.can_wire(),
                notice,
                yesterday: &yesterday,
                shares,
                made: nq.made.as_deref(),
                once: &once,
                releases: &releases,
                environments,
                env_states,
                relabel,
                allow,
                allow_preview,
                status_page,
                confirm: openlens_ui::Confirm::parse(nq.confirm.as_deref()),
                errors,
                pending: openlens_ui::Pending::parse(nq.confirm.as_deref(), nq.item.as_deref()),
                edit: nq.edit.as_deref(),
                counts,
                setup,
                alerts,
            },
        ),
    )
}

/// The latest releases, suggested on the share-link form (#403).
async fn latest_releases(state: &AppState, project: &str, zone: &str) -> Vec<String> {
    let f = crate::api::FilterQuery::default().filters(zone);
    openlens_engine::filter_options(&state.query, project, &f, None)
        .await
        .map(|b| b.newest_releases.into_iter().map(|r| r.release).collect())
        .unwrap_or_default()
}

/// The setup steps of a project (#403): its checklist in `setup.status`
/// (#799), the single source shared with `verify` and `onboarding`.
pub(crate) fn setup_steps(state: &AppState, project: &str) -> Vec<openlens_ui::SetupStep> {
    match openlens_engine::commands::setup::project_setup(state, project) {
        Ok(Some(s)) => openlens_ui::project_setup_steps(&s),
        _ => Vec::new(),
    }
}

/// Required setup steps (done, total) (#403), for the line of Home (#1316).
pub(crate) fn setup_count(state: &AppState, project: &str) -> (usize, usize) {
    match openlens_engine::commands::setup::project_setup(state, project) {
        Ok(Some(s)) => (s.done, s.total),
        _ => (0, 0),
    }
}

#[derive(Deserialize)]
pub(crate) struct ConfirmForm {
    #[serde(default)]
    confirm: String,
}
