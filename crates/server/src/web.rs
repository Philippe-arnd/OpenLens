//! Dashboard routes (server-rendered, D-011).

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use maud::Markup;
use serde::Deserialize;
use serde_json::json;

use crate::api::FilterQuery;
use crate::{AppState, auth};

mod appearance;
mod board_view;
mod goto;
mod heatmap;
mod login;
mod my_tokens;
mod password_toggle;
mod replays;
mod second_factor;
mod welcome_account;
pub(crate) use appearance::{
    current_admin, current_name, current_portfolio, current_signed, display_layer,
};
pub(crate) use board_view::render_board;
use board_view::*;
use heatmap::*;
use login::*;
use replays::*;
pub(crate) use second_factor::totp_card;
pub(crate) use welcome_account::has_sign_in;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(home))
        .route("/login", get(login_page).post(login))
        .route("/login/email", post(login_email))
        .route("/login/password", post(login_password))
        .route("/login/totp", post(second_factor::login_totp))
        .route("/me/password", post(crate::users::me_password))
        .route("/me/totp/start", post(second_factor::me_totp_start))
        .route("/me/totp/enable", post(second_factor::me_totp_enable))
        .route("/me/totp/cancel", post(second_factor::me_totp_cancel))
        .route("/me/totp/disable", post(second_factor::me_totp_disable))
        .route(
            "/projects",
            get(projects_page).post(crate::settings::create),
        )
        .route("/welcome", get(welcome_page).post(welcome_create))
        .route(
            "/welcome/account",
            get(welcome_account::page).post(welcome_account::create),
        )
        .route("/users", get(crate::users::page).post(crate::users::invite))
        .route(
            "/users/{id}",
            get(crate::users::edit_page).post(crate::users::update),
        )
        .route("/users/{id}/{action}", post(crate::users::action))
        .route(
            "/me",
            get(crate::users::me_page).post(crate::users::me_save),
        )
        .route("/me/sign-in", get(crate::users::sign_in_page))
        .route("/me/tokens", get(my_tokens::page))
        .route("/me/tokens/{id}/revoke", post(my_tokens::revoke))
        .route(
            "/me/appearance",
            get(appearance::appearance_page).post(appearance::appearance_save),
        )
        .route("/settings", get(appearance::instance_home))
        .route("/settings/about", get(appearance::about))
        .route("/logout", post(logout))
        .route("/l/{token}", get(login_link_page).post(login_link))
        .route("/p/{project}", get(board))
        .route("/p/{project}/go", get(goto::go))
        .route("/p/{project}/events", get(events))
        .route("/p/{project}/errors", get(errors_page))
        .route("/p/{project}/pages", get(pages_page))
        .route("/p/{project}/replays", get(replays_page))
        .route("/p/{project}/replays/{session}", get(player_page))
        .route(
            "/p/{project}/replays/{session}/comments",
            post(crate::comments::add),
        )
        .route(
            "/p/{project}/replays/{session}/comments/{id}/delete",
            post(crate::comments::delete),
        )
        .route(
            "/p/{project}/replays/{session}/timeline.json",
            get(replay_timeline),
        )
        .route(
            "/p/{project}/replays/{session}/events.json",
            get(replay_events),
        )
        .route("/p/{project}/watch", get(watch_churned))
        .route("/p/{project}/heatmap", get(heatmap_page))
        .route("/p/{project}/icon", get(crate::icon::icon))
        .route(
            "/p/{project}/timeline",
            get(crate::timeline::page).post(crate::timeline::add),
        )
        .route(
            "/p/{project}/timeline/{nid}/delete",
            post(crate::timeline::delete),
        )
        .route("/p/{project}/settings/share", post(crate::share::create))
        .route(
            "/p/{project}/settings/share/{lid}/revoke",
            post(crate::share::revoke),
        )
        .route("/s/{token}", get(crate::share::view))
        .route(
            "/p/{project}/settings/alerts",
            get(crate::settings::alerts_page).post(crate::settings::alerts),
        )
        .route(
            "/p/{project}/settings/environments",
            get(crate::settings::environments_page).post(crate::settings::environments),
        )
        .route(
            "/p/{project}/settings/{tab}",
            get(crate::settings::tab_page),
        )
        .route("/p/{project}/setup", get(crate::settings::setup_page))
        .route(
            "/p/{project}/setup/app-url",
            post(crate::settings::setup_app_url),
        )
        .route(
            "/p/{project}/settings/alerts/test",
            post(crate::settings::alerts_test),
        )
        .route("/p/{project}/uptime", get(crate::settings::uptime))
        .route(
            "/settings/ai",
            get(crate::ask::ai_page).post(crate::ask::ai_save),
        )
        .route(
            "/p/{project}/ask",
            get(crate::ask::page).post(crate::ask::ask),
        )
        .route("/p/{project}/ask/confirm", post(crate::ask::confirm))
        .route("/p/{project}/ask/clear", post(crate::ask::clear))
        .route("/p/{project}/ask/privacy", post(crate::ask::privacy))
        .route("/p/{project}/ask/sent", get(crate::ask::sent))
        .route("/p/{project}/ask/export.md", get(crate::ask::export))
        .route("/p/{project}/tickets", get(crate::tickets::list))
        .route("/p/{project}/tickets/target", post(crate::tickets::target))
        // Next actions (#715, D-114).
        .route("/p/{project}/actions", get(crate::next_actions::page))
        .route(
            "/p/{project}/actions/{action}/approve",
            post(crate::next_actions::approve),
        )
        .route(
            "/p/{project}/actions/{action}/dismiss",
            post(crate::next_actions::dismiss),
        )
        .route(
            "/settings/tokens",
            get(crate::tokens::page).post(crate::tokens::create),
        )
        .route("/settings/tokens/{id}/revoke", post(crate::tokens::revoke))
        .route("/settings/tokens/{id}/owner", post(crate::tokens::assign))
        .route(
            "/settings/sessions/revoke",
            post(crate::tokens::sign_out_everywhere),
        )
        .route("/settings/storage", get(crate::storage::page))
        .route("/settings/storage/s3", post(crate::storage::s3))
        .route("/settings/storage/cold", post(crate::storage::cold))
        .route("/settings/storage/backups", post(crate::storage::plan))
        .route(
            "/settings/storage/backups/run",
            post(crate::storage::run_now),
        )
        .route(
            "/settings/storage/backups/latest.tar.gz",
            get(crate::storage::latest),
        )
        .route(
            "/p/{project}/features",
            get(crate::features::page).post(crate::features::edit),
        )
        .route(
            "/p/{project}/features/{file}",
            get(crate::features::feature_or_download),
        )
        .route("/p/{project}/people/{who}", get(crate::explore::person))
        .route(
            "/p/{project}/people/{who}/forget",
            post(crate::privacy::forget),
        )
        .route(
            "/p/{project}/people/{who}/export.json",
            get(crate::privacy::export),
        )
        .route("/audit", get(crate::privacy::audit_page))
        .route("/p/{project}/breakdown", get(crate::explore::breakdown))
        .route("/p/{project}/audience", get(crate::explore::audience))
        .route("/p/{project}/forms", get(crate::explore::forms))
        .route("/p/{project}/acquisition", get(crate::explore::acquisition))
        .route("/p/{project}/retention", get(crate::explore::retention))
        .route("/p/{project}/churn", get(crate::explore::churn))
        .route(
            "/p/{project}/churn/audience",
            post(crate::explore::make_audience),
        )
        .route(
            "/p/{project}/churn/{file}",
            get(crate::explore::at_risk_export),
        )
        .route("/p/{project}/revenue", get(crate::explore::revenue))
        .route(
            "/p/{project}/goals",
            get(crate::goals::page).post(crate::goals::create),
        )
        .route(
            "/p/{project}/goals/{gid}/delete",
            post(crate::goals::delete),
        )
        .route(
            "/p/{project}/objectives",
            post(crate::goals::create_objective),
        )
        .route(
            "/p/{project}/objectives/{oid}/delete",
            post(crate::goals::delete_objective),
        )
        .route("/p/{project}/flows", get(crate::explore::flows))
        .route("/p/{project}/live", get(crate::explore::live))
        .route(
            "/p/{project}/sql",
            get(crate::explore::sql_page).post(crate::explore::sql_run),
        )
        .route(
            "/p/{project}/flags-edit",
            get(crate::manage::flag_page).post(crate::manage::flag_save),
        )
        .route(
            "/p/{project}/flags/{key}/delete",
            post(crate::manage::flag_delete),
        )
        .route(
            "/p/{project}/surveys-edit",
            get(crate::manage::survey_page).post(crate::manage::survey_save),
        )
        .route(
            "/p/{project}/surveys/{key}/delete",
            post(crate::manage::survey_delete),
        )
        .route(
            "/p/{project}/settings",
            get(crate::settings::page).post(crate::settings::save),
        )
        .route(
            "/p/{project}/settings/rotate-key",
            post(crate::settings::rotate),
        )
        .route(
            "/p/{project}/settings/delete",
            post(crate::settings::delete),
        )
        .route("/p/{project}/export", get(crate::settings::export))
        .route("/p/{project}/digest", get(digest_page))
        .route("/p/{project}/heatmap.json", get(heatmap_json))
        .route("/p/{project}/heatmap/overlay", get(heatmap_overlay))
        .route("/assets/player.js", get(player_js))
        .route("/assets/player.css", get(player_css))
        .route("/assets/player/{file}", get(replays::player_hashed))
        .route("/assets/app.css", get(css))
        .route("/assets/app/{file}", get(css_hashed))
        .route(
            "/assets/password-toggle/{file}",
            get(password_toggle::password_toggle_js),
        )
        .route("/assets/copy/{file}", get(password_toggle::copy_js))
        .route("/assets/tz/{file}", get(password_toggle::tz_js))
        .route("/assets/dialog/{file}", get(password_toggle::dialog_js))
        .route("/assets/favicon.svg", get(favicon))
        .route("/favicon.ico", get(favicon))
        .route("/theme/{mode}", get(set_theme))
        .route("/nav/{mode}", get(set_nav))
}

/// Strict headers for every HTML page: same-origin first-party scripts
/// only, no inline code (D-136), no framing.
pub(crate) fn html_page(status: StatusCode, m: Markup) -> Response {
    html(status, m)
}

fn html(status: StatusCode, m: Markup) -> Response {
    // Every dashboard page reports the browser's zone (#858, D-136).
    let page = openlens_ui::with_tz_script(m.into_string());
    let csp = password_toggle::csp(&page);
    let mut r = (status, axum::response::Html(page)).into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    // The dashboard is never shared across origins (#671); `/c.js`, `/r.js`
    // and ingestion are cross-origin by design and do not come through here.
    h.insert(
        "cross-origin-opener-policy",
        HeaderValue::from_static("same-origin"),
    );
    h.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    h.insert(
        "permissions-policy",
        HeaderValue::from_static(
            "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), bluetooth=(), accelerometer=(), gyroscope=(), magnetometer=()",
        ),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

pub(crate) fn to_login() -> Response {
    Redirect::to("/login").into_response()
}

fn with_cookie(mut r: Response, cookie: &str) -> Response {
    if let Ok(v) = HeaderValue::from_str(cookie) {
        r.headers_mut().append(header::SET_COOKIE, v);
    }
    r
}

async fn favicon() -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        openlens_ui::FAVICON,
    )
        .into_response()
}

/// The stylesheet at its old, unhashed URL, for pages cached before #579:
/// a short cache, since its content changes with each release.
async fn css() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        openlens_ui::CSS,
    )
        .into_response()
}

/// The stylesheet at its content-hashed URL (#579), cached for a year: a
/// new release links a new name. Only the current name answers.
async fn css_hashed(Path(file): Path<String>) -> Response {
    if file != openlens_ui::css_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        openlens_ui::CSS,
    )
        .into_response()
}

async fn home(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let meta = state.meta.clone();
    let viewer = auth::viewer(&state, &headers);
    // An App maintainer's sign-in lands on their Get started until their
    // agent called (#841).
    if viewer
        .as_ref()
        .is_some_and(|v| crate::maintainers::needs_agent(&state, v))
    {
        return Redirect::to("/setup").into_response();
    }
    let viewer_admin = viewer.as_ref().is_some_and(crate::setup::shown_to);
    let visible = tokio::task::spawn_blocking(move || meta.projects())
        .await
        .map(|r| {
            r.map(|ps| {
                ps.into_iter()
                    .filter(|p| viewer.as_ref().is_some_and(|v| v.can_see(&p.id)))
                    .collect::<Vec<_>>()
            })
        });
    match visible {
        Ok(Ok(ps)) if ps.len() > 1 => Redirect::to("/projects").into_response(),
        Ok(Ok(ps)) => match ps.first() {
            Some(p) => Redirect::to(&format!("/p/{}", p.id)).into_response(),
            // Before the first project, an admin of every project gets the
            // Get started card (#777); the others the plain message.
            None if viewer_admin => match crate::setup::status(&state).await {
                Some(s) => html(StatusCode::OK, openlens_ui::get_started_page(&s)),
                None => html(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    openlens_ui::message("Oops", "The metadata store is unavailable."),
                ),
            },
            // #860 C: a maintainer or a viewer gets their *Get started*,
            // which says no project was shared with them yet.
            None => match auth::viewer(&state, &headers) {
                Some(v) => crate::maintainers::page(&state, &v).await,
                None => to_login(),
            },
        },
        _ => html(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message("Oops", "The metadata store is unavailable."),
        ),
    }
}

async fn project(state: &AppState, id: String) -> Option<openlens_meta::Project> {
    let meta = state.meta.clone();
    tokio::task::spawn_blocking(move || meta.project(&id))
        .await
        .ok()?
        .ok()?
}

#[derive(Deserialize)]
struct EventsQuery {
    #[serde(flatten)]
    f: FilterQuery,
    family: Option<String>,
    person: Option<String>,
    path: Option<String>,
    days: Option<String>,
    sort: Option<String>,
    before: Option<String>,
    skip: Option<String>,
}

async fn events(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let raw = raw.unwrap_or_default();
    let Ok(q) = serde_urlencoded::from_str::<EventsQuery>(&raw) else {
        return html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", "Unreadable filters."),
        );
    };
    let some = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let f = q.f.filters(&auth::tz_for(&state, &headers));
    let eq = openlens_engine::EventQuery {
        event: some(&q.f.event),
        family: some(&q.family),
        person: some(&q.person),
        path: some(&q.path),
        days: some(&q.days).and_then(|d| d.parse().ok()),
        sort: some(&q.sort).filter(|s| s == "event" || s == "person"),
        before: some(&q.before),
        skip: some(&q.skip).and_then(|d| d.parse().ok()).unwrap_or(0),
        limit: 100,
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let map = crate::load_map(&state, &p.id).await;
    let (b, rows) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        openlens_engine::event_list(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m), &eq)
    );
    match (b, rows) {
        (Ok(mut b), Ok(mut rows)) => {
            crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
            keep_recorded(&state, &p.id, &mut rows, |r| &mut r.session_id);
            // The next page keeps every filter: a cursor when newest first,
            // an offset for the other sorts.
            let next = (rows.len() == eq.limit).then(|| {
                let kept: Vec<(String, String)> =
                    serde_urlencoded::from_str::<Vec<(String, String)>>(&raw)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|(k, _)| k != "before" && k != "skip")
                        .collect();
                let mut kept = kept;
                match eq.sort {
                    Some(_) => kept.push(("skip".into(), (eq.skip + eq.limit).to_string())),
                    None => kept.push((
                        "before".into(),
                        rows.last().map(|r| r.timestamp.clone()).unwrap_or_default(),
                    )),
                }
                format!(
                    "/p/{}/events?{}",
                    p.id,
                    serde_urlencoded::to_string(&kept).unwrap_or_default()
                )
            });
            html(
                StatusCode::OK,
                openlens_ui::events(&info, &b, &rows, &f, &eq, next.as_deref()),
            )
        }
        (Err(e), _) | (_, Err(e)) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e.to_string()),
        ),
    }
}

/// The page the user came from, as a same-origin path, else `/`. A path
/// that a browser could read as another host (`//x`, `/\x`) is refused.
fn back_to(headers: &HeaderMap) -> String {
    let base = crate::public_url(headers);
    headers
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| r.strip_prefix(base.as_str()))
        .filter(|p| safe_local_path(p))
        .unwrap_or("/")
        .to_owned()
}

/// A path on this server: starts with one `/`, and has no backslash or
/// control character (browsers turn `/\host` into `//host`).
fn safe_local_path(p: &str) -> bool {
    p.starts_with('/')
        && !p.starts_with("//")
        && !p.bytes().any(|b| b == b'\\' || b.is_ascii_control())
}

/// `GET /theme/{auto|light|dark}`: remember the theme (cookie, 1 year) and
/// go back to the page the user came from (same-origin paths only).
async fn set_theme(headers: HeaderMap, Path(mode): Path<String>) -> Response {
    let mode = match mode.as_str() {
        "light" | "dark" => mode,
        _ => "auto".to_owned(),
    };
    let back = back_to(&headers);
    let cookie = format!("ol_theme={mode}; Path=/; SameSite=Lax; Max-Age=31536000");
    with_cookie(Redirect::to(&back).into_response(), &cookie)
}

/// `GET /nav/{collapsed|expanded}`: remember whether the sidebar shows only
/// icons (cookie, 1 year), then go back.
async fn set_nav(headers: HeaderMap, Path(mode): Path<String>) -> Response {
    let mode = if mode == "collapsed" {
        "collapsed"
    } else {
        "expanded"
    };
    let back = back_to(&headers);
    let cookie = format!("ol_nav={mode}; Path=/; SameSite=Lax; Max-Age=31536000");
    with_cookie(Redirect::to(&back).into_response(), &cookie)
}

tokio::task_local! {
    /// The theme and sidebar choice of the request being served (#300).
    static PREFS: openlens_ui::Prefs;
}

/// The current request's display choices, for `openlens_ui` (a page
/// rendered outside a request gets the defaults).
pub(crate) fn current_prefs() -> openlens_ui::Prefs {
    PREFS.try_with(|p| *p).unwrap_or_default()
}

/// Read the theme and sidebar cookies once and keep them for the request,
/// so the template writes them on `<html>` (#300): no response is read
/// back or rewritten. Only known values are kept.
pub(crate) async fn theme_layer(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let prefs = {
        let cookie = |name: &str| auth::cookie(req.headers(), name);
        openlens_ui::Prefs {
            theme: match cookie("ol_theme").as_deref() {
                Some("light") => Some("light"),
                Some("dark") => Some("dark"),
                _ => None,
            },
            nav_collapsed: cookie("ol_nav").as_deref() == Some("collapsed"),
        }
    };
    PREFS.scope(prefs, next.run(req)).await
}

tokio::task_local! {
    /// The project whose menu an instance page keeps (#403).
    static NAV_PROJECT: Option<openlens_ui::NavProject>;
}

/// For `openlens_ui`: the current request's [`NAV_PROJECT`].
pub(crate) fn current_nav_project() -> Option<openlens_ui::NavProject> {
    NAV_PROJECT.try_with(Clone::clone).ok().flatten()
}

/// Instance pages keep a project menu (#403): remember the last project
/// page visited (`ol_last` cookie), and on the instance pages show that
/// project when the viewer still sees it, else their only project.
pub(crate) async fn nav_layer(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = req.uri().path().to_owned();
    let visited = path
        .strip_prefix("/p/")
        .map(|rest| rest.split('/').next().unwrap_or(""))
        .filter(|id| openlens_replay::valid_id(id))
        .map(str::to_owned);
    let instance = [
        "/settings/about",
        "/settings/tokens",
        "/settings/ai",
        "/settings/storage",
        "/settings/alerts",
        "/settings/status-page",
        "/audit",
        "/users",
        "/me",
    ]
    .iter()
    .any(|p| path == *p || path.starts_with(&format!("{p}/")));
    let nav = if instance {
        auth::viewer(&state, req.headers()).and_then(|viewer| {
            let projects = state.meta.projects().ok()?;
            let seen: Vec<_> = projects
                .into_iter()
                .filter(|p| viewer.can_see(&p.id))
                .collect();
            let last = auth::cookie(req.headers(), "ol_last");
            let pick = seen
                .iter()
                .find(|p| last.as_deref() == Some(p.id.as_str()))
                .or_else(|| seen.first().filter(|_| seen.len() == 1))?;
            Some(openlens_ui::NavProject {
                id: pick.id.clone(),
                name: pick.name.clone(),
                key: pick.api_key.clone(),
            })
        })
    } else {
        None
    };
    let r = crate::icon::with_dir(&state, NAV_PROJECT.scope(nav, next.run(req))).await;
    match visited {
        Some(id)
            if r.status().is_success()
                && r.headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.starts_with("text/html")) =>
        {
            crate::icon::fetch_if_missing(&state, &id);
            with_cookie(
                r,
                &format!("ol_last={id}; Path=/; SameSite=Lax; HttpOnly; Max-Age=31536000"),
            )
        }
        _ => r,
    }
}

async fn errors_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::api::ErrorsQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = q.filters.filters(&auth::tz_for(&state, &headers));
    let origin = q.origin();
    let shell = openlens_ui::waiting_shell(
        "Errors",
        &openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        },
        "Computing the errors…",
        None,
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, errors_content(state, p, f, origin)).await
}

/// The Errors page of `p`, computed now.
async fn errors_content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    origin: openlens_engine::Origin,
) -> Response {
    let map = crate::load_map(&state, &p.id).await;
    let src = openlens_engine::source(map.as_ref().map(|(m, _)| m));
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let routes_in = openlens_engine::commands::routes::ListInput {
        project: p.id.clone(),
        environment: Some(f.environment.clone()),
        days: None,
    };
    let deps_in = openlens_engine::commands::dependencies::ListInput {
        project: p.id.clone(),
        environment: Some(f.environment.clone()),
        days: None,
    };
    let caller = openlens_engine::commands::Caller::default();
    let (b, groups, routes, deps, failed) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        openlens_engine::error_groups_of(&state.query, &p.id, &src, &f, origin),
        <openlens_engine::commands::routes::List as openlens_engine::commands::Command>::run(
            &state, &caller, routes_in
        ),
        <openlens_engine::commands::dependencies::List as openlens_engine::commands::Command>::run(
            &state, &caller, deps_in
        ),
        openlens_engine::failed_requests(&state.query, &p.id, &src, &f)
    );
    match (b, groups) {
        (Ok(mut b), Ok(g)) => {
            crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
            let mut g = with_replays(&state, &p.id, g).await;
            keep_recorded(&state, &p.id, &mut g, |x| &mut x.last_session);
            let original = crate::resolve_frames(&state, &p.id, &g).await;
            html(
                StatusCode::OK,
                openlens_ui::errors(
                    &info,
                    &b,
                    &g,
                    &original,
                    &f,
                    origin,
                    openlens_ui::ErrorsBackend {
                        routes: routes.ok().as_ref(),
                        dependencies: deps.ok().as_ref(),
                        failed: failed.ok().as_ref(),
                    },
                ),
            )
        }
        (Err(e), _) | (_, Err(e)) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e.to_string()),
        ),
    }
}

async fn pages_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FilterQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = q.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // The list runs `pages.list`, as the MCP `pages` tool does (#961).
    let (b, list, vitals) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        pages_for(&state, &p, f.clone()),
        openlens_engine::vitals(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m))
    );
    // The vitals are a column: without them the page still shows the rest.
    let vitals = vitals.unwrap_or_default();
    let (b, list) = (
        b.map_err(|e| e.to_string()),
        list.map_err(|e| e.to_string()),
    );
    match (b, list) {
        (Ok(mut b), Ok(l)) => {
            crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
            html(
                StatusCode::OK,
                openlens_ui::pages(&info, &b, &l, &vitals, &f),
            )
        }
        (Err(e), _) | (_, Err(e)) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e),
        ),
    }
}

async fn projects_page(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
) -> Response {
    let meta = state.meta.clone();
    let Ok(Ok(ps)) = tokio::task::spawn_blocking(move || meta.projects()).await else {
        return html(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message("Oops", "The metadata store is unavailable."),
        );
    };
    let mut list = Vec::new();
    for p in ps.into_iter().filter(|p| viewer.can_see(&p.id)) {
        let (recent_events, last_event) =
            openlens_engine::reads::recent_activity(&state.query, &p.id).await;
        let (meta, id) = (state.meta.clone(), p.id.clone());
        let app = tokio::task::spawn_blocking(move || {
            openlens_engine::commands::alerts::status(&meta, &id)
        })
        .await
        .ok();
        list.push(openlens_ui::ProjectSummary {
            recent_events,
            last_event,
            app_state: app.as_ref().map_or("unknown", |a| a.state),
            incidents: app.as_ref().map_or(0, |a| a.open.len()),
            id: p.id,
            name: p.name,
        });
    }
    list.sort_by_key(|p| std::cmp::Reverse(p.recent_events));
    let setup = crate::setup::pending_for(&state, Some(&viewer)).await;
    html(
        StatusCode::OK,
        openlens_ui::projects(&list, viewer.admin, viewer.can_wire(), setup.as_ref()),
    )
}

async fn digest_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let mailed = std::env::var("OPENLENS_SMTP_URL").is_ok_and(|s| !s.is_empty())
        && std::env::var("OPENLENS_DIGEST_TO").is_ok_and(|s| s.contains('@'));
    match crate::digest::compute(&state, &p, &crate::public_url(&headers)).await {
        Ok((d, _)) => {
            let info = openlens_ui::ProjectInfo {
                id: &p.id,
                name: &p.name,
                key: &p.api_key,
            };
            html(StatusCode::OK, openlens_ui::digest(&info, &d, mailed))
        }
        Err(e) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e.to_string()),
        ),
    }
}

/// Access rules for every dashboard route (D-016): a user only reaches the
/// projects they may see, and only admins change things (any non-GET under
/// a project) or manage users.
pub(crate) async fn access_layer(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = req.uri().path().to_owned();
    let viewer = auth::viewer(&state, req.headers());
    // Project pages need a session (or the bearer token): fail closed here
    // rather than in each handler (#294). The icon too: it would tell who
    // a project id belongs to, and it fetches from the app's site.
    if viewer.is_none() && path.starts_with("/p/") && !auth::has_bearer(&state, req.headers()) {
        // Data files (JSON, CSV) answer 401; pages send to the login.
        let file = path
            .rsplit('/')
            .next()
            .is_some_and(|last| last.contains('.'));
        if file {
            return (StatusCode::UNAUTHORIZED, "sign in first").into_response();
        }
        return to_login();
    }
    if let (Some(v), Some(rest)) = (&viewer, path.strip_prefix("/p/")) {
        let project = rest.split('/').next().unwrap_or("");
        if !v.can_see(project) {
            return html(
                StatusCode::FORBIDDEN,
                openlens_ui::message("Not for you", "You do not have access to this project."),
            );
        }
        // Who may change what is the handler's to say: a handler that
        // changes a project takes `access::ProjectWrite` (#339).
    }
    next.run(req).await
}

/// `groups` with their linked browser sessions marked when a recording of
/// them exists (#624), checked off the async threads.
pub(crate) async fn with_replays(
    state: &AppState,
    project: &str,
    groups: Vec<openlens_engine::ErrorGroup>,
) -> Vec<openlens_engine::ErrorGroup> {
    if groups.iter().all(|g| g.linked.is_empty()) {
        return groups;
    }
    let root = state.data_dir.clone();
    let project = project.to_owned();
    let kept = groups.clone();
    tokio::task::spawn_blocking(move || {
        let mut groups = groups;
        openlens_engine::mark_replays(&root, &project, &mut groups);
        groups
    })
    .await
    .unwrap_or(kept)
}

/// Forget the session of each item whose session has no recording, so
/// a page's replay links never open an empty player (#1040). One file
/// check per distinct session; the items are a page's rows.
pub(crate) fn keep_recorded<T>(
    state: &AppState,
    project: &str,
    items: &mut [T],
    session: impl Fn(&mut T) -> &mut Option<String>,
) {
    let mut known: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
    for item in items.iter_mut() {
        let s = session(item);
        let unrecorded = match s.as_deref() {
            Some(id) => !*known
                .entry(id.to_owned())
                .or_insert_with(|| openlens_replay::exists(&state.data_dir, project, id)),
            None => false,
        };
        if unrecorded {
            *s = None;
        }
    }
}

#[cfg(test)]
mod back_tests {
    #[test]
    fn only_local_paths_are_followed() {
        for ok in ["/", "/p/app/events?env=prod", "/p/a/replays/s1#t", "/%0d"] {
            assert!(super::safe_local_path(ok), "{ok}");
        }
        for bad in [
            "//evil.com",
            "/\\evil.com",
            "/\\/evil.com",
            "https://evil.com",
            "evil",
            "/\tx",
        ] {
            assert!(!super::safe_local_path(bad), "{bad}");
        }
    }
}
