//! `DELETE /api/projects/{project}/data` (#1412, D-424): what a project
//! collected goes, the project and what its team set up stay, and the other
//! projects lose nothing.

use serde_json::json;

use super::team::api_as;
use super::*;

const URI: &str = "/api/projects/shop/data?confirm=Shop";

/// Send events to the project of `key`; they wait to be written.
async fn send(h: &Harness, key: &str, events: serde_json::Value) {
    let body = json!({ "key": key, "batch": events }).to_string();
    let (s, _) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK);
}

fn visit(who: &str) -> serde_json::Value {
    json!([
        { "event": "$identify", "distinct_id": who, "properties": { "$role": "owner" } },
        { "event": "order_paid", "distinct_id": who }
    ])
}

/// How many `order_paid` of `project` are in the files.
async fn paid(h: &Harness, project: &str) -> i64 {
    openlens_server::flush_now(&h.state).unwrap();
    let sql = "SELECT count(*) AS n FROM raw_events WHERE event = 'order_paid'";
    let r = h.state.query.sql(project, sql).await.unwrap();
    r.rows[0]["n"].as_i64().unwrap()
}

/// The project `Shop`, beside the first one: its key.
fn shop(h: &Harness) -> String {
    h.state.meta.create_project("Shop", None).unwrap().api_key
}

/// How many lines of the audit log are about an erasure.
fn audited(h: &Harness) -> usize {
    let log = h.state.meta.audit_log(100).unwrap();
    let said = format!("{log:?}");
    said.matches("project.erase_data").count()
}

#[tokio::test]
async fn the_name_and_the_right_are_needed_or_nothing_goes() {
    let h = harness();
    let key = shop(&h);
    send(&h, &key, visit("ana")).await;
    assert_eq!(paid(&h, "shop").await, 1);
    for uri in [
        "/api/projects/shop/data",
        "/api/projects/shop/data?confirm=",
        "/api/projects/shop/data?confirm=shop",
        "/api/projects/shop/data?confirm=default",
    ] {
        let (s, v) = api_as(&h, "DELETE", uri, "adm_test", "").await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{uri}: {v}");
    }
    let unknown = "/api/projects/nope/data?confirm=nope";
    let (s, _) = api_as(&h, "DELETE", unknown, "adm_test", "").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let meta = &h.state.meta;
    for scope in ["read", "write"] {
        let made = meta.create_api_token(scope, None, "agent", openlens_meta::OWNER);
        let (s, _) = api_as(&h, "DELETE", URI, &made.unwrap().1, "").await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{scope}");
    }
    let (s, _) = api_as(&h, "DELETE", URI, "wrong", "").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(paid(&h, "shop").await, 1);
    assert_eq!(audited(&h), 0);
}

#[tokio::test]
async fn what_it_collected_goes_and_the_rest_stays() {
    let h = harness();
    let key = shop(&h);
    let meta = &h.state.meta;
    for (id, key) in [("shop", &key), ("default", &h.key)] {
        send(&h, key, visit("bo")).await;
        send(&h, key, visit("ana")).await;
        meta.set_project_setting(id, "goals", "[]").unwrap();
        for tree in ["replay", "sourcemaps"] {
            let dir = h.state.data_dir.join(format!("{tree}/project={id}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("a"), "x").unwrap();
        }
    }
    let forget = "/api/projects/shop/people/bo/forget";
    let (s, _) = api_as(&h, "DELETE", forget, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((paid(&h, "shop").await, paid(&h, "default").await), (1, 2));
    // One in the files, one that waits to be written.
    let waiting = json!([{
        "event": "order_paid", "distinct_id": "ana",
        "uuid": "0192d6a4-8f3e-7c2a-9b1d-3e5f7a9c1b2d"
    }]);
    send(&h, &key, waiting.clone()).await;

    let (s, v) = api_as(&h, "DELETE", URI, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let said = json!({ "done": true, "s3_copy_pending": false, "left": [] });
    assert_eq!(v, said);
    assert_eq!((paid(&h, "shop").await, paid(&h, "default").await), (0, 2));
    let there = |path: &str| h.state.data_dir.join(path).exists();
    assert!(!there("replay/project=shop"));
    assert!(there("sourcemaps/project=shop/a"));
    assert!(there("replay/project=default/a") && there("sourcemaps/project=default/a"));
    for id in ["shop", "default"] {
        assert!(meta.project_setting(id, "goals").unwrap().is_some(), "{id}");
    }
    assert_eq!(audited(&h), 1);

    // The key still works. What comes now counts, also what was erased and
    // comes again; who was forgotten stays forgotten.
    send(&h, &key, waiting).await;
    send(&h, &key, visit("bo")).await;
    assert_eq!(paid(&h, "shop").await, 1);
}

#[tokio::test]
async fn a_part_that_cannot_go_is_named_and_a_second_run_ends_it() {
    let h = harness();
    let key = shop(&h);
    send(&h, &key, visit("ana")).await;
    assert_eq!(paid(&h, "shop").await, 1);
    h.state.meta.lose_table_for_tests("uptime_days").unwrap();
    let (s, v) = api_as(&h, "DELETE", URI, "adm_test", "").await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    let said = v.to_string();
    assert!(
        said.contains("run it again") && said.contains("people"),
        "{said}"
    );
    assert_eq!(paid(&h, "shop").await, 0, "the rest went");
    h.state.meta.find_table_for_tests("uptime_days").unwrap();
    let (s, v) = api_as(&h, "DELETE", URI, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(audited(&h), 2, "both runs are in the log");
}
