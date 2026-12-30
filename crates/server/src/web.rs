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
mod assets;
mod board_view;
mod digest;
mod errors_page;
mod events_page;
mod goto;
mod heatmap;
mod login;
mod my_tokens;
mod pages_page;
mod password_toggle;
mod prefs;
mod projects;
mod replays;
mod second_factor;
mod welcome_account;
pub(crate) use appearance::{
    current_admin, current_latest_release, current_name, current_payment, current_portfolio,
    current_projects, current_signed, current_waiting, display_layer,
};
use assets::*;
pub(crate) use board_view::render_board;
use board_view::*;
use digest::*;
use errors_page::*;
use events_page::*;
use heatmap::*;
pub(crate) use login::send_login_link;
use login::*;
use pages_page::*;
use prefs::*;
pub(crate) use prefs::{current_nav_project, current_prefs, nav_layer, theme_layer};
use projects::*;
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
        .route("/p/{project}/board/seen", post(board_seen))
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
        .route("/p/{project}/ask/decline", post(crate::ask::decline))
        .route("/p/{project}/ask/clear", post(crate::ask::clear))
        .route("/p/{project}/ask/privacy", post(crate::ask::privacy))
        .route("/p/{project}/ask/sent", get(crate::ask::sent))
        .route("/p/{project}/ask/export.md", get(crate::ask::export))
        .route("/p/{project}/tickets", get(crate::tickets::moved))
        .route("/p/{project}/tickets/target", post(crate::tickets::target))
        // Next actions (#715, D-114).
        .route("/p/{project}/actions", get(crate::next_actions::page))
        // Before the pages by id: an id is a hash, never this word.
        .route(
            "/p/{project}/actions/history",
            get(crate::next_history::page),
        )
        .route(
            "/p/{project}/actions/{action}",
            get(crate::next_action_page::page),
        )
        .route(
            "/p/{project}/actions/{action}/record",
            post(crate::next_action_page::record),
        )
        .route(
            "/p/{project}/actions/{action}/approve",
            post(crate::next_actions::approve),
        )
        .route(
            "/p/{project}/actions/{action}/ask",
            post(crate::next_actions::ask_more),
        )
        .route(
            "/p/{project}/actions/{action}/dismiss",
            post(crate::next_actions::dismiss),
        )
        .route(
            "/p/{project}/actions/{action}/undo",
            post(crate::next_actions::undo),
        )
        .route(
            "/p/{project}/actions/{action}/predict",
            post(crate::next_actions::predict),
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
            "/p/{project}/map",
            get(crate::features::page).post(crate::features::edit),
        )
        .route(
            "/p/{project}/features",
            get(crate::features_list::page).post(crate::features::edit),
        )
        .route(
            "/p/{project}/features/{file}",
            get(crate::features::feature_or_download),
        )
        .route("/p/{project}/handbook", get(crate::handbook::page))
        .route("/p/{project}/handbook.md", get(crate::handbook::markdown))
        .route("/p/{project}/feedback", get(crate::feedback::page))
        .route(
            "/p/{project}/feedback/themes",
            post(crate::feedback_themes::switch),
        )
        .route(
            "/p/{project}/feedback/sent",
            get(crate::feedback_themes::sent),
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
        .route("/audit", get(crate::audit_log::page))
        .route("/audit.csv", get(crate::audit_log::csv))
        .route("/p/{project}/breakdown", get(crate::explore::breakdown))
        .route("/p/{project}/accounts", get(crate::explore::accounts))
        .route("/p/{project}/audience", get(crate::explore::audience))
        .route(
            "/p/{project}/audience/visitors",
            get(crate::explore::visitors),
        )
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
            get(crate::explore::quiet_export),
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
            "/p/{project}/goals/{gid}/change",
            post(crate::goals::change),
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
        .route("/p/{project}/settings/left", post(crate::settings::left))
        .route("/p/{project}/settings/icon", post(crate::settings::icon))
        .route(
            "/p/{project}/settings/rotate-key",
            post(crate::settings::rotate),
        )
        .route(
            "/p/{project}/settings/delete",
            post(crate::settings::delete),
        )
        .route(
            "/p/{project}/settings/erase-data",
            post(crate::settings::erase_data),
        )
        .route(
            "/p/{project}/settings/person",
            get(crate::settings::find_person),
        )
        .route("/p/{project}/export", get(crate::settings::export))
        .route("/p/{project}/digest", get(digest_page))
        .route("/p/{project}/digest/email", post(digest_email))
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
        .route("/assets/palette/{file}", get(password_toggle::palette_js))
        .route("/assets/toast/{file}", get(password_toggle::toast_js))
        .route("/assets/filters/{file}", get(password_toggle::filters_js))
        .route("/assets/info/{file}", get(password_toggle::info_js))
        .route("/assets/goal/{file}", get(password_toggle::goal_js))
        .route("/assets/cards/{file}", get(password_toggle::cards_js))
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

async fn project(state: &AppState, id: String) -> Option<openlens_meta::Project> {
    let meta = state.meta.clone();
    tokio::task::spawn_blocking(move || meta.project(&id))
        .await
        .ok()?
        .ok()?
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
    if viewer.is_none() && path.starts_with("/p/") {
        match crate::scopes::page_bearer(&state, req.extensions(), req.headers()) {
            Ok(true) => {}
            Ok(false) => {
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
            Err(r) => return *r,
        }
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
