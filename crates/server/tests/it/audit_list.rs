//! The audit log: what an entry says, how it is searched, and its CSV
//! (#1414).

use super::*;
use crate::team::api_as;

fn email(local: &str) -> String {
    format!("{local}{}example.com", '\u{40}')
}

/// The entries `query` keeps, as (code, detail).
async fn found(h: &Harness, query: &str) -> Vec<(String, String)> {
    let uri = format!("/api/audit?{query}");
    let (s, v) = api_as(h, "GET", &uri, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{query}: {v}");
    let text = |e: &serde_json::Value, k: &str| e[k].as_str().unwrap().to_owned();
    v["audit"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (text(e, "action"), text(e, "detail")))
        .collect()
}

#[tokio::test]
async fn an_entry_says_what_was_set_and_never_a_secret() {
    let h = harness();
    let owner = login_cookie(&h).await;
    for (uri, form) in [
        (
            "/settings/ai",
            "action=save&preset=custom&provider=openai-compatible&base_url=http://127.0.0.1:9/v1&model=m1&key=very-secret-1",
        ),
        (
            "/settings/storage/s3",
            "action=save&bucket=kept&region=eu&endpoint=http://127.0.0.1:9&access_key=very-secret-2&secret=very-secret-3",
        ),
        (
            "/settings/storage/backups",
            "schedule=weekly&hour=4&weekday=2&keep=5",
        ),
    ] {
        let (s, page) = post_form_body(&h, uri, &owner, form).await;
        assert_eq!(s, StatusCode::OK, "{uri}: {page}");
    }
    let channel =
        r#"{"target":"https://127.0.0.1/very-secret-4","kind":"webhook","label":"On call"}"#;
    let (s, v) = api_as(&h, "POST", "/api/alert-channels", "adm_test", channel).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let test = format!("/api/alert-channels/{}/test", v["id"]);
    let (s, v) = api_as(&h, "POST", &test, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let quiet =
        r#"{"quiet":[22,7],"down_wait":4,"cert":false,"health_path":"/up?key=very-secret-5"}"#;
    let uri = "/api/projects/default/alerts";
    let (s, v) = api_as(&h, "PUT", uri, "adm_test", quiet).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let body =
        serde_json::json!({"email": email("ann"), "role": "viewer", "projects": ["default"]});
    invite(&h, body).await;

    let log = found(&h, "").await;
    let of = |code: &str| {
        let entry = log.iter().find(|e| e.0 == code);
        entry.unwrap_or_else(|| panic!("{code}: {log:?}")).1.clone()
    };
    assert_eq!(of("ai.settings"), "openai-compatible, model m1");
    assert_eq!(of("storage.s3_save"), "kept");
    assert_eq!(
        of("backup.plan"),
        "weekly on day 2 at 4:00 UTC, keep 5, in the default folder, copy to S3 off"
    );
    assert!(of("alert_channels.add").contains("\"On call\""));
    assert!(of("alert_channels.test").ends_with(": not delivered"));
    let alerts = of("alerts.update");
    for part in [
        "wait 4 min",
        "certificate off",
        "quiet hours 22:00 to 7:00 UTC",
    ] {
        assert!(alerts.contains(part), "{alerts}");
    }
    let invited = of("user.invite");
    assert!(
        invited.contains("viewer, projects default (api)"),
        "{invited}"
    );
    assert!(!format!("{log:?}").contains("very-secret"), "{log:?}");
}

/// A log with an entry of a person, of their token, and of the server.
fn filled(h: &Harness) {
    let meta = &h.state.meta;
    let ann = email("ann");
    meta.invite_user(&ann, Some("Ann Lee"), "viewer", None)
        .unwrap();
    let token = format!("api token \"nightly\" (t1) of {ann}");
    for (who, project, code, detail) in [
        (ann.as_str(), Some("default"), "flag.save", "=1+1"),
        (token.as_str(), Some("shop"), "goal.set", "100%, \"soon\""),
        ("openlens", None, "backup.run", "@night"),
    ] {
        meta.audit(who, project, code, detail).unwrap();
    }
}

#[tokio::test]
async fn the_log_is_found_by_text_project_and_person_page_by_page() {
    let h = harness();
    filled(&h);
    for (query, codes) in [
        ("", vec!["backup.run", "goal.set", "flag.save"]),
        ("project=shop", vec!["goal.set"]),
        ("actor=ann%20LEE", vec!["goal.set", "flag.save"]),
        ("actor=ann%40example", vec!["goal.set", "flag.save"]),
        ("actor=nightly", vec!["goal.set"]),
        ("actor=soon", vec![]),
        ("text=FLAG", vec!["flag.save"]),
        ("text=ann%20lee&project=default", vec!["flag.save"]),
        // A value, not a pattern and not SQL.
        ("text=%25", vec!["goal.set"]),
        ("text=%27%20OR%201%3D1%20--", vec![]),
        ("project=%27%20OR%20%27a%27%3D%27a", vec![]),
    ] {
        let got: Vec<String> = found(&h, query).await.into_iter().map(|e| e.0).collect();
        assert_eq!(got, codes, "{query}");
    }
    let mut before = String::new();
    let mut seen = Vec::new();
    for _ in 0..3 {
        let uri = format!("/api/audit?limit=1{before}");
        let (_, v) = api_as(&h, "GET", &uri, "adm_test", "").await;
        seen.push(v["audit"][0].clone());
        before = format!("&before={}", v["before"]);
    }
    let codes: Vec<_> = seen.iter().map(|e| e["action"].as_str().unwrap()).collect();
    assert_eq!(codes, ["backup.run", "goal.set", "flag.save"]);
    assert_eq!(seen[0]["by"]["kind"], "server");
    // The stored text stays, beside its parts.
    assert!(
        seen[1]["actor"]
            .as_str()
            .unwrap()
            .starts_with("api token \"nightly\"")
    );
    assert_eq!(
        seen[1]["by"],
        serde_json::json!({"name": "nightly", "kind": "token", "owner": "Ann Lee"})
    );
    assert_eq!(seen[2]["by"]["name"], "Ann Lee");
    for bad in ["limit=0", "limit=1001"] {
        let uri = format!("/api/audit?{bad}");
        let (s, _) = api_as(&h, "GET", &uri, "adm_test", "").await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn the_csv_has_the_same_filters_and_no_formula() {
    let h = harness();
    filled(&h);
    let owner = login_cookie(&h).await;
    let r = get(&h, "/audit.csv?project=default", Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()["content-type"], "text/csv; charset=utf-8");
    let csv = body_text(r).await;
    let mut lines = csv.lines();
    assert_eq!(lines.next(), Some("time,actor,project,code,detail"));
    let only = lines.next().unwrap();
    assert!(only.contains(" UTC,"), "{csv}");
    assert!(only.ends_with(",default,flag.save,'=1+1"), "{csv}");
    assert_eq!(lines.next(), None, "{csv}");
    let all = body_text(get(&h, "/audit.csv", Some(&owner), false).await).await;
    assert!(all.contains(",backup.run,'@night\n"), "{all}");
    assert!(all.contains(",goal.set,\"100%, \"\"soon\"\"\"\n"), "{all}");

    h.state.meta.lose_table_for_tests("audit").unwrap();
    let r = get(&h, "/audit.csv", Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn the_page_keeps_its_filters_and_grows() {
    let h = harness();
    filled(&h);
    let owner = login_cookie(&h).await;
    let page = async |uri: &str| {
        let r = get(&h, uri, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{uri}");
        body_text(r).await
    };
    let html = page("/audit").await;
    assert!(html.contains("Set a flag: =1+1"), "{html}");
    assert!(html.contains("Token of Ann Lee") && html.contains("OpenLens itself"));
    assert!(!html.contains("flag.save") && !html.contains("Show more"));
    let html = page("/audit?project=shop").await;
    assert!(html.contains("Set a goal") && !html.contains("Set a flag"));
    // "shop" is no project here: its id shows, and stays chosen.
    assert!(html.contains("/audit.csv?project=shop"), "{html}");
    assert!(page("/audit?text=nowhere").await.contains("Nothing found."));

    for k in 0..120 {
        let meta = &h.state.meta;
        meta.audit("owner", None, "backup.run", &format!("n{k}"))
            .unwrap();
    }
    let html = page("/audit").await;
    assert_eq!(html.matches("<li id=\"e-").count(), 100);
    assert!(html.contains("/audit?limit=200#e-"), "{html}");
    let html = page("/audit?limit=200").await;
    assert!(html.matches("<li id=\"e-").count() >= 123, "all of them");
    assert!(!html.contains("Show more"));
}
