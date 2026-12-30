//! Integration tests for `openlens-server` (one binary per crate).

// Test helpers may unwrap: a failure here is a test failure (clippy.toml
// already allows it inside #[test] functions; this extends it to helpers).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use openlens_meta::Meta;
use openlens_server::AppState;
use openlens_storage::{FlushPolicy, Writer, count_rows};
use tower::ServiceExt;

mod access;
mod accounts;
mod agent_views;
mod agent_visitors;
mod agents;
mod ai_lines;
mod ai_outcomes;
mod ai_settings;
mod alert_channel_lines;
mod alert_channels;
mod alert_email;
mod alert_rules;
mod allowlist;
mod announcements;
mod anonymous_mode;
mod approvals;
mod arrivals;
mod ask;
mod assets;
mod audience_page;
mod audit_list;
mod auth;
mod board_cache;
mod board_jobs;
mod change_trail;
mod check_ins;
mod churn_window;
mod decisions_inbox;
mod decisions_undo;
mod digest_mail;
mod digest_people;
mod digest_week;
mod environments;
mod erase_data;
mod erasure;
mod errors_page;
mod event_pages;
mod events_curve;
mod evidence;
mod feature_health;
mod feature_tabs;
mod features;
mod features_list;
mod feedback_list;
mod findings;
mod flag_marks;
mod flags_list;
mod followup;
mod forms_page;
mod frictions;
mod goal_dialog;
mod goal_guardrails;
mod goto;
mod handbook;
mod home_blocks;
mod hooks;
mod ingest;
mod insight_candidates;
mod instance_status_lines;
mod instance_status_page;
mod learnings;
mod lifecycle_page;
mod links;
mod lists;
mod login_email;
mod maintainers;
mod manage;
mod mcp_http;
mod menus;
mod mood;
mod my_tokens;
mod next_actions_frictions;
mod next_history;
mod not_great;
mod orders;
mod otlp;
mod pages;
mod pages_list;
mod person_page;
mod portfolio;
mod privacy;
mod probes;
mod quiet_people;
mod reach;
mod real_journeys;
mod recommendation_page;
mod recordings;
mod recurring;
mod refusals;
mod release_impact;
mod releases;
mod releases_page;
mod replay_csp;
mod replay_story;
mod replays_list;
mod routes;
mod searches;
mod sessions;
mod settings_alerts;
mod settings_data;
mod settings_environments;
mod settings_forms;
mod settings_general;
mod settings_sharing;
mod settings_tabs;
mod setup;
mod share_notes;
mod slo;
mod status_page;
mod storage_lines;
mod subtraction;
mod survey_access;
mod survey_texts;
mod surveys_list;
mod team;
mod team_page;
mod teams;
mod themes_erasure;
mod time_zone;
mod timeline_page;
mod token_owners;
mod totp;
mod tracking_plan;
mod transfer;
mod unhappy;
mod unread;
mod unreadable;
mod users;
mod verify_features;
mod voice;
mod welcome_account;
mod write_errors;

struct Harness {
    _dir: tempfile::TempDir,
    state: State,
    key: String,
}

/// The server's state, with the router made for it. Making one takes some
/// 50 ms in a debug build, more than most requests: those of a test share it,
/// until the test changes the state.
#[derive(Clone)]
struct State {
    of: AppState,
    app: Arc<Mutex<Option<axum::Router>>>,
}

impl std::ops::Deref for State {
    type Target = AppState;

    fn deref(&self) -> &AppState {
        &self.of
    }
}

impl std::ops::DerefMut for State {
    fn deref_mut(&mut self) -> &mut AppState {
        self.app = Arc::default();
        &mut self.of
    }
}

fn router(state: State) -> axum::Router {
    let mut app = state.app.lock().unwrap();
    app.get_or_insert_with(|| openlens_server::router(state.of.clone()))
        .clone()
}

fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let meta = Meta::in_memory().unwrap();
    let key = meta.ensure_default_project(None).unwrap().api_key;
    let (writer, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let meta = Arc::new(meta);
    let of = AppState {
        query: openlens_query::QueryEngine::new(dir.path(), openlens_query::Limits::default())
            .with_identity(openlens_server::identity::source(meta.clone())),
        meta,
        writer: Arc::new(Mutex::new(writer)),
        data_dir: dir.path().to_path_buf(),
        admin_token_hash: openlens_meta::sha256_hex("adm_test").into(),
        session_key: "session-key-for-tests".into(),
        boards: Default::default(),
        flushing: Default::default(),
        metrics: Default::default(),
        disk_space: openlens_server::disk_space,
        session_gen: Default::default(),
        caches: Default::default(),
    };
    Harness {
        _dir: dir,
        state: State {
            of,
            app: Arc::default(),
        },
        key,
    }
}

async fn post(
    h: &Harness,
    uri: &str,
    body: Vec<u8>,
    gzip: bool,
) -> (StatusCode, serde_json::Value) {
    let mut req = Request::post(uri).header("content-type", "application/json");
    if gzip {
        req = req.header("content-encoding", "gzip");
    }
    let resp = router(h.state.clone())
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

fn batch(key: &str) -> Vec<u8> {
    serde_json::json!({
        "key": key,
        "batch": [
            {"event": "$identify", "distinct_id": "u1", "properties": {"$role": "owner"}},
            {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/"}},
            {"event": "", "distinct_id": "u1"}
        ]
    })
    .to_string()
    .into_bytes()
}

async fn get(
    h: &Harness,
    uri: &str,
    cookie: Option<&str>,
    bearer: bool,
) -> axum::response::Response {
    let mut req = Request::get(uri);
    if let Some(c) = cookie {
        req = req.header("cookie", c);
    }
    if bearer {
        req = req.header("authorization", "Bearer adm_test");
    }
    router(h.state.clone())
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn login_cookie(h: &Harness) -> String {
    let resp = router(h.state.clone())
        .oneshot(
            Request::post("/login")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("token=adm_test"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(resp.status().is_redirection());
    let set = resp.headers()["set-cookie"].to_str().unwrap().to_owned();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax"));
    set.split(';').next().unwrap().to_owned()
}

/// The "Continue" button of a login link page.
async fn use_link(h: &Harness, path: &str) -> axum::response::Response {
    router(h.state.clone())
        .oneshot(
            Request::post(path)
                .header("sec-fetch-site", "same-origin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

async fn body_text(r: axum::response::Response) -> String {
    String::from_utf8(
        axum::body::to_bytes(r.into_body(), 1 << 22)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

async fn invite(h: &Harness, body: serde_json::Value) -> String {
    let resp = router(h.state.clone())
        .oneshot(
            Request::post("/api/login-links")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1 << 20)
            .await
            .unwrap(),
    )
    .unwrap();
    let url = v["url"].as_str().unwrap();
    let r = use_link(h, &url[url.find("/l/").unwrap()..]).await;
    r.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn post_form(h: &Harness, uri: &str, cookie: &str, body: &str) -> StatusCode {
    post_form_answer(h, uri, cookie, body).await.status()
}

/// Where a form that was accepted leads.
async fn post_form_location(h: &Harness, uri: &str, cookie: &str, body: &str) -> String {
    let r = post_form_answer(h, uri, cookie, body).await;
    assert_eq!(r.status(), StatusCode::SEE_OTHER, "{body}");
    r.headers()["location"].to_str().unwrap().to_owned()
}

async fn post_form_answer(
    h: &Harness,
    uri: &str,
    cookie: &str,
    body: &str,
) -> axum::response::Response {
    router(h.state.clone())
        .oneshot(
            Request::post(uri)
                .header("cookie", cookie)
                .header("origin", "http://localhost:8686")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn post_form_body(h: &Harness, uri: &str, cookie: &str, body: &str) -> (StatusCode, String) {
    let r = post_form_answer(h, uri, cookie, body).await;
    let s = r.status();
    (s, body_text(r).await)
}
