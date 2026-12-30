//! #1186: what the metadata store cannot read is not shown as nothing.
//! `/flags` answers an error, so a browser keeps the flags it had; a share
//! link does not look expired, and the settings do not look unset.

use super::*;

async fn flags(h: &Harness, key: &str) -> axum::response::Response {
    get(h, &format!("/flags?key={key}&distinct_id=u1"), None, false).await
}

#[tokio::test]
async fn flags_that_cannot_be_read_are_an_error_not_an_empty_list() {
    let h = harness();
    assert_eq!(flags(&h, &h.key).await.status(), StatusCode::OK);
    let unknown = flags(&h, "pk_nope").await;
    assert_eq!(unknown.status(), StatusCode::UNAUTHORIZED);
    for table in ["projects", "flags", "surveys", "feature_maps"] {
        let h = harness();
        h.state.meta.lose_table_for_tests(table).unwrap();
        let r = flags(&h, &h.key).await;
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE, "{table}");
        assert_eq!(r.headers()["access-control-allow-origin"], "*", "{table}");
        assert_eq!(r.headers()["cache-control"], "no-store", "{table}");
        let body: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
        assert!(body.get("flags").is_none(), "{table}: {body}");
    }
}

/// The address of a new link to the board.
pub(super) async fn board_link(h: &Harness) -> String {
    let owner = login_cookie(h).await;
    let form = "scope=board&days=30";
    let (s, page) = post_form_body(h, "/p/default/settings/share", &owner, form).await;
    assert_eq!(s, StatusCode::OK);
    let token = page.split("/s/").nth(1).unwrap();
    let token = token.split([' ', '<', '&', '"']).next().unwrap();
    format!("/s/{token}")
}

#[tokio::test]
async fn a_shared_board_says_what_it_could_not_read_and_is_not_kept() {
    let h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let link = board_link(&h).await;
    h.state.meta.lose_table_for_tests("findings").unwrap();
    // Twice: the first one was not kept.
    for _ in 0..2 {
        let r = get(&h, &link, None, false).await;
        assert_eq!(r.status(), StatusCode::OK, "the rest of the board shows");
        assert_eq!(r.headers()["cache-control"], "no-store");
        let html = body_text(r).await;
        assert!(
            html.contains("The findings could not be read now"),
            "{html}"
        );
        assert!(!html.contains("no such table"), "never why");
    }
    h.state.meta.lose_table_for_tests("share_links").unwrap();
    let r = get(&h, &link, None, false).await;
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    let html = body_text(r).await;
    assert!(!html.contains("expired") && !html.contains("no such table"));
}

/// #1206: a block of the board that fails leaves the others. The page and
/// the API name it; what decides from a board refuses.
#[tokio::test]
async fn a_board_shows_the_blocks_it_could_read_and_names_the_other() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let vitals = "approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples";
    h.state.query = h.state.query.failing_for_tests(&[vitals]);

    let r = get(&h, "/api/projects/default/board", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let board: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(
        board["unread"],
        serde_json::json!([{ "block": "vitals", "reason": "memory" }])
    );
    assert!(board.get("vitals").is_none(), "not an empty list: {board}");
    assert_eq!(board["users"]["wau"], 1, "{board}");
    let r = get(&h, "/api/projects/default/kpi-report", None, true).await;
    assert_ne!(r.status(), StatusCode::OK);
    assert!(body_text(r).await.contains("vitals"), "it says which");

    // Home has no Web Vitals block; it says the same of one that it shows.
    // On a new server: this one serves the board it has just computed.
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let (owner, link) = (login_cookie(&h).await, board_link(&h).await);
    h.state.query = h.state.query.failing_for_tests(&["count(*) AS visits, "]);
    let why = "more memory than the server gives";
    let note = "Could not be read now";
    let r = get(&h, "/p/default", Some(&owner), false).await;
    let html = body_text(r).await;
    assert!(html.contains(note), "{html}");
    assert!(html.contains(why) && html.contains("Active people"));
    // Behind a link: the same, but why, and it is not kept.
    for _ in 0..2 {
        let r = get(&h, &link, None, false).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()["cache-control"], "no-store");
        let html = body_text(r).await;
        assert!(html.contains(note), "{html}");
        assert!(!html.contains(why), "never why");
    }
}

/// Ask starts from the numbers of the board, kept for a day. When they could
/// not be read, it says so to the model and reads them at the next question.
#[tokio::test]
async fn ask_does_not_keep_a_brief_without_its_numbers() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let reply = Arc::new(Mutex::new("Ten.".to_owned()));
    let base = super::voice::fake_model(sent.clone(), reply).await;
    let form = format!("action=save&preset=ollama&base_url={base}");
    let (s, page) = post_form_body(&h, "/settings/ai", &owner, &form).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let ask = async |h: &Harness| {
        post_form(h, "/p/default/ask", &owner, "question=how+many").await;
        sent.lock().unwrap().last().cloned().unwrap()
    };
    let works = h.state.query.clone();
    h.state.query = works.failing_for_tests(&["AS dau, "]);
    let numbers = "## Last 30 days";
    let first = ask(&h).await;
    assert!(!first.contains(numbers), "{first}");
    assert!(first.contains("numbers of the last 30 days could not be read"));
    h.state.query = works;
    let second = ask(&h).await;
    assert!(second.contains(numbers), "{second}");
}

/// The Heatmap tab opens the most viewed page. It said that no page was
/// viewed yet when it could not read them.
#[tokio::test]
async fn a_heatmap_whose_pages_cannot_be_read_is_an_error() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let tab = async |h: &Harness| get(h, "/p/default/heatmap", Some(&owner), false).await;
    assert_eq!(tab(&h).await.status(), StatusCode::OK);
    h.state.query = h.state.query.failing_for_tests(&["count(*) AS views, "]);
    let r = tab(&h).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    assert!(body_text(r).await.contains("show that"));
}

#[tokio::test]
async fn settings_that_cannot_be_read_do_not_look_unset() {
    for (table, tab) in [("share_links", "sharing"), ("feature_maps", "install")] {
        let h = harness();
        let owner = login_cookie(&h).await;
        let page = format!("/p/default/settings/{tab}");
        let before = get(&h, &page, Some(&owner), false).await;
        assert_eq!(before.status(), StatusCode::OK, "{tab}");
        h.state.meta.lose_table_for_tests(table).unwrap();
        let r = get(&h, &page, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE, "{tab}");
        assert!(body_text(r).await.contains("could not be read now"));
    }
}

/// An audit log that cannot be read is not one where nothing happened.
#[tokio::test]
async fn an_audit_log_that_cannot_be_read_is_an_error() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let page = async |h: &Harness| get(h, "/audit", Some(&owner), false).await;
    let api = async |h: &Harness| get(h, "/api/audit", None, true).await;
    assert_eq!(page(&h).await.status(), StatusCode::OK);
    assert_eq!(api(&h).await.status(), StatusCode::OK);
    h.state.meta.lose_table_for_tests("audit").unwrap();
    for r in [page(&h).await, api(&h).await] {
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
        let said = body_text(r).await;
        assert!(said.contains("audit log could not be read now"), "{said}");
    }
}

/// Surveys that cannot be read are not a project without any, and nothing
/// is saved over them.
#[tokio::test]
async fn surveys_that_cannot_be_read_are_an_error() {
    let h = harness();
    let owner = login_cookie(&h).await;
    h.state.meta.lose_table_for_tests("surveys").unwrap();
    for page in ["/p/default/surveys", "/p/default/surveys-edit?key=nps"] {
        let r = get(&h, page, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE, "{page}");
        assert!(body_text(r).await.contains("could not be read now"));
    }
    let new = "key=nps&question=Useful%3F&kind=rating&trigger=saved&sample=10";
    for (uri, form) in [
        ("/p/default/surveys-edit", new),
        ("/p/default/surveys/nps", "sample=5"),
    ] {
        let (s, html) = post_form_body(&h, uri, &owner, form).await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{uri}: {html}");
    }
    let all = "/api/projects/default/surveys";
    let one = "/api/projects/default/surveys/nps";
    let survey = r#"{"key":"nps","question":"Useful?","kind":"rating","trigger":"saved","enabled":true,"sample":10}"#;
    for (method, uri, body) in [("GET", all, ""), ("PUT", one, survey)] {
        let (s, v) = crate::team::api_as(&h, method, uri, "adm_test", body).await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{method}: {v}");
        assert!(v.get("surveys").is_none(), "{v}");
    }
}

/// Without their answers, the surveys still show, and the answers are said
/// to be unread instead of none.
#[tokio::test]
async fn answers_that_cannot_be_read_do_not_look_like_no_answer() {
    let mut h = harness();
    let owner = login_cookie(&h).await;
    let uri = "/api/projects/default/surveys/nps";
    let survey = r#"{"key":"nps","question":"Useful?","kind":"rating","trigger":"saved","enabled":true,"sample":10}"#;
    let (s, v) = crate::team::api_as(&h, "PUT", uri, "adm_test", survey).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let html = async |h: &Harness| {
        let r = get(h, "/p/default/surveys", Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK);
        body_text(r).await
    };
    assert!(html(&h).await.contains("0 answers"));
    h.state.query = h.state.query.failing_for_tests(&["AND event = '$survey'"]);
    let page = html(&h).await;
    assert!(page.contains("The answers could not be read now") && page.contains("Useful?"));
    assert!(!page.contains("0 answers"), "{page}");
    // In the words of the board, not those of the error.
    assert!(page.contains("more memory than the server gives a query"));
    let r = get(&h, "/api/projects/default/surveys", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(v["surveys"][0]["key"], "nps");
    assert!(
        v.get("results").is_none() && v["results_unread"].is_string(),
        "{v}"
    );
}

/// An exit survey that is there is not said to be missing on the *Churn*
/// page when its answers, or the surveys, cannot be read.
#[tokio::test]
async fn an_exit_survey_that_cannot_be_read_does_not_look_missing() {
    let mut h = harness();
    let owner = login_cookie(&h).await;
    let map = "churn_event: cancelled\nfeatures:\n  - key: notes\n    name: Notes\n    success: saved\n    entry: { routes: ['/notes'] }\n";
    crate::voice::put_map(&h, map).await;
    let html = async |h: &Harness| {
        let r = get(h, "/p/default/churn", Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK);
        body_text(r).await
    };
    let (unread, none) = (
        "The answers of the exit survey could not be read now",
        "No survey is triggered on",
    );
    let page = html(&h).await;
    assert!(page.contains(none) && !page.contains(unread), "{page}");
    let uri = "/api/projects/default/surveys/why";
    let survey = r#"{"key":"why","question":"Why?","kind":"text","trigger":"cancelled","enabled":true,"sample":100}"#;
    let (s, v) = crate::team::api_as(&h, "PUT", uri, "adm_test", survey).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // Nobody answered it yet: it is there all the same.
    let page = html(&h).await;
    assert!(page.contains("no answer in the last 30 days"), "{page}");
    assert!(!page.contains(none) && !page.contains(unread), "{page}");
    let whole = h.state.query.clone();
    h.state.query = whole.failing_for_tests(&["AND event = '$survey'"]);
    let page = html(&h).await;
    assert!(page.contains(unread) && !page.contains(none), "{page}");
    h.state.query = whole;
    h.state.meta.lose_table_for_tests("surveys").unwrap();
    let page = html(&h).await;
    assert!(page.contains(unread) && !page.contains(none), "{page}");
}

/// A feature map that cannot be read is not a project without one: the
/// page offered to write a first map, and the API said to push one.
#[tokio::test]
async fn a_feature_map_that_cannot_be_read_is_an_error() {
    let h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let map = "features:\n  - key: docs\n    name: Docs\n    entry: { routes: ['/docs/*'] }\n";
    h.state.meta.save_feature_map("default", map).unwrap();
    let none = get(&h, "/p/default/map?v=9", Some(&owner), false).await;
    assert_eq!(none.status(), StatusCode::NOT_FOUND, "no such version");
    let pages = [
        "/p/default/map",
        "/p/default/map?v=1",
        "/p/default/features/docs",
        "/p/default/features/map.yaml",
    ];
    let api = ["health", "versions"].map(|p| format!("/api/projects/default/feature-map/{p}"));
    for page in pages {
        let r = get(&h, page, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{page}");
    }
    h.state.meta.lose_table_for_tests("feature_maps").unwrap();
    for page in pages {
        let r = get(&h, page, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE, "{page}");
        assert!(body_text(r).await.contains("could not be read now"));
    }
    let form = "action=check&yaml=features%3A+%5B%5D";
    let (s, html) = post_form_body(&h, "/p/default/map", &owner, form).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{html}");
    for uri in api {
        let (s, v) = crate::team::api_as(&h, "GET", &uri, "adm_test", "").await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{uri}: {v}");
        assert!(v.get("versions").is_none(), "{v}");
    }
}

/// A timeline that cannot be read is not one where nothing happened.
#[tokio::test]
async fn a_timeline_that_cannot_be_read_is_an_error() {
    for table in ["audit", "incidents", "notes"] {
        let h = harness();
        let owner = login_cookie(&h).await;
        let page = async |h: &Harness| get(h, "/p/default/timeline", Some(&owner), false).await;
        let api = async |h: &Harness| get(h, "/api/projects/default/timeline", None, true).await;
        assert_eq!(page(&h).await.status(), StatusCode::OK);
        assert_eq!(api(&h).await.status(), StatusCode::OK);
        h.state.meta.lose_table_for_tests(table).unwrap();
        for r in [page(&h).await, api(&h).await] {
            assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE, "{table}");
            let said = body_text(r).await;
            assert!(said.contains("timeline could not be read now"), "{said}");
        }
    }
}

/// A note or a comment that the store cannot delete is not somebody
/// else's.
#[tokio::test]
async fn a_delete_that_fails_does_not_say_not_yours() {
    let h = harness();
    let owner = login_cookie(&h).await;
    for (table, uri) in [
        ("notes", "/p/default/timeline/1/delete"),
        ("replay_comments", "/p/default/replays/s1/comments/1/delete"),
    ] {
        let (s, _) = post_form_body(&h, uri, &owner, "confirm=delete").await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{uri}: there is none");
        h.state.meta.lose_table_for_tests(table).unwrap();
        let (s, html) = post_form_body(&h, uri, &owner, "confirm=delete").await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{uri}: {html}");
        assert!(html.contains("could not be deleted now"), "{html}");
    }
}

/// Jobs that cannot be read are not a project where none checks in, and
/// their switch is not shown as off: saving it would turn it off.
#[tokio::test]
async fn jobs_that_cannot_be_read_are_said_without_their_switch() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let html = async |h: &Harness| {
        let r = get(h, "/p/default/uptime", Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK);
        body_text(r).await
    };
    let switch = "/uptime/jobs/availability";
    assert!(html(&h).await.contains(switch));
    h.state.meta.lose_table_for_tests("jobs").unwrap();
    let page = html(&h).await;
    assert!(page.contains("The jobs could not be read now"), "{page}");
    assert!(!page.contains("No job has checked in yet") && !page.contains(switch));
}

/// Web Vitals that cannot be read are not a site without measurements.
#[tokio::test]
async fn web_vitals_that_cannot_be_read_are_said_on_the_pages_page() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let html = async |h: &Harness| {
        let r = get(h, "/p/default/pages", Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK);
        body_text(r).await
    };
    let unread = "The Web Vitals could not be read now";
    assert!(!html(&h).await.contains(unread));
    let vitals = "approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples";
    h.state.query = h.state.query.failing_for_tests(&[vitals]);
    let page = html(&h).await;
    assert!(page.contains(unread), "{page}");
    assert!(!page.contains("No measurements yet"), "{page}");
}

/// "Watch one" on the Churn page: sessions that cannot be read are not
/// sessions that nobody recorded.
#[tokio::test]
async fn churned_sessions_that_cannot_be_read_are_an_error() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let uri = "/p/default/watch?churned_at=billing&env=staging&role=owner";
    let watch = async |h: &Harness| get(h, uri, Some(&owner), false).await;
    let none = watch(&h).await;
    assert_eq!(none.status(), StatusCode::OK);
    assert!(body_text(none).await.contains("No recording yet"));
    h.state.query = h
        .state
        .query
        .failing_for_tests(&["WHERE gone = 1 AND place = "]);
    let r = watch(&h).await;
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        body_text(r)
            .await
            .contains("sessions could not be read now")
    );
}

/// Without the releases, the timeline shows the rest and says it.
#[tokio::test]
async fn a_timeline_without_its_releases_says_so() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let note = h
        .state
        .meta
        .add_note("default", &today, "owner", "owner", "New prices");
    assert!(note.unwrap() > 0);
    let releases = "row_number() OVER (ORDER BY everyone DESC, events DESC";
    h.state.query = h.state.query.failing_for_tests(&[releases]);
    let api = get(&h, "/api/projects/default/timeline", None, true).await;
    let api = body_text(api).await;
    assert!(api.contains(r#""releases_unread":true"#), "{api}");
    assert!(api.contains("New prices"), "{api}");
    let r = get(&h, "/p/default/timeline", Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK);
    let page = body_text(r).await;
    assert!(
        page.contains("The releases could not be read now"),
        "{page}"
    );
    assert!(page.contains("New prices"), "{page}");
}

/// What is beside the errors and cannot be read is named on their page.
#[tokio::test]
async fn the_errors_page_names_what_it_could_not_read() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let html = async |h: &Harness| {
        let r = get(h, "/p/default/errors", Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK);
        body_text(r).await
    };
    assert!(!html(&h).await.contains("Could not be read now"));
    let broken = ["event = '$request_failed') x", " AS host, sum("];
    h.state.query = h.state.query.failing_for_tests(&broken);
    let page = html(&h).await;
    let said = "Could not be read now: failed requests, dependencies.";
    assert!(page.contains(said), "{page}");
}

/// Whether there is a deploy hook to rotate is not guessed: without the
/// answer, the old URL stopped with no confirmation.
#[tokio::test]
async fn a_deploy_hook_that_cannot_be_read_is_not_rotated() {
    let h = harness();
    let owner = login_cookie(&h).await;
    h.state.meta.lose_table_for_tests("deploy_hooks").unwrap();
    let (s, html) = post_form_body(&h, "/p/default/releases/hook", &owner, "").await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        html.contains("could not be read now, so nothing was changed"),
        "{html}"
    );
}

/// The projects shared with someone, when they cannot be read, are not
/// none: *Get started* said to ask an admin for one.
#[tokio::test]
async fn shared_projects_that_cannot_be_read_are_an_error() {
    let h = harness();
    let who = serde_json::json!({"email": format!("reader{}example.org", '@'), "role": "viewer", "projects": ["default"]});
    let viewer = invite(&h, who).await;
    let start = async |h: &Harness| get(h, "/setup", Some(&viewer), false).await;
    assert_eq!(start(&h).await.status(), StatusCode::OK);
    h.state.meta.lose_table_for_tests("projects").unwrap();
    let r = start(&h).await;
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        body_text(r)
            .await
            .contains("Your projects could not be read now")
    );
}
