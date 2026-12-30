//! People measured anonymously although they are signed in (#1233, D-295,
//! D-296): what the server makes of the mark that the browser sends.

use std::collections::BTreeSet;

use super::*;

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) Firefox/132.0";

/// Send `batch` as the browser at `ip` does.
async fn send(h: &Harness, ip: &str, batch: serde_json::Value) {
    let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
    let resp = router(h.state.clone())
        .oneshot(
            Request::post("/capture")
                .header("content-type", "application/json")
                .header("x-forwarded-for", ip)
                .header("user-agent", UA)
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// A page view of `id`, in the session that the server makes.
fn view(id: &str) -> serde_json::Value {
    serde_json::json!({"event": "$pageview", "distinct_id": id, "session_id": "$cookieless", "properties": {"$pathname": "/"}})
}

/// The different values of `column` in the stored events that have one.
async fn stored(h: &Harness, column: &str) -> BTreeSet<String> {
    openlens_server::flush_now(&h.state).unwrap();
    let sql = format!("SELECT DISTINCT {column} AS v FROM raw_events");
    let r = h.state.query.sql("default", &sql).await.unwrap();
    r.rows
        .iter()
        .filter_map(|x| x.get("v")?.as_str().map(str::to_owned))
        .collect()
}

#[tokio::test]
async fn signing_in_keeps_the_hash_and_the_session() {
    let h = harness();
    let since = || h.state.meta.anonymous_users_since("default").unwrap();
    send(
        &h,
        "198.51.100.23",
        serde_json::json!([view("$cookieless")]),
    )
    .await;
    assert_eq!(since(), None, "a visitor is not a signed-in person");

    send(
        &h,
        "198.51.100.23",
        serde_json::json!([view("$cookieless"), view("$cookieless_user")]),
    )
    .await;
    let first = since();
    assert!(first.is_some(), "the project uses the anonymous mode");
    send(
        &h,
        "198.51.100.23",
        serde_json::json!([view("$cookieless_user")]),
    )
    .await;
    assert_eq!(since(), first);

    let ids = stored(&h, "distinct_id").await;
    let visitor = ids.iter().find_map(|d| d.strip_prefix("ck_"));
    let user = ids.iter().find_map(|d| d.strip_prefix("cku_"));
    assert!(ids.len() == 2 && visitor.is_some(), "{ids:?}");
    assert_eq!(visitor, user, "the same hash");
    let sessions = stored(&h, "session_id").await;
    assert_eq!(sessions.len(), 1, "{sessions:?}");
}

#[tokio::test]
async fn a_daily_id_that_a_client_made_up_is_not_kept() {
    let h = harness();
    let forged = "0123456789abcdef0123";
    send(
        &h,
        "198.51.100.23",
        serde_json::json!([
            view("$cookieless"),
            view(&format!("ck_{forged}")),
            view(&format!("cku_{forged}")),
            // An app's own ids may start the same.
            view("ck_live"),
        ]),
    )
    .await;
    let ids = stored(&h, "distinct_id").await;
    assert!(ids.contains("ck_live"), "{ids:?}");
    assert!(!ids.iter().any(|d| d.contains(forged)), "{ids:?}");
    assert_eq!(ids.len(), 3, "the client's own two ids: {ids:?}");
}

#[tokio::test]
async fn a_daily_id_never_becomes_a_person_nor_leads_to_one() {
    let h = harness();
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    let login = |id: &str, anon: &str| serde_json::json!({"event": "$identify", "distinct_id": id, "session_id": "s1", "properties": {"$anon_distinct_id": anon}});
    send(
        &h,
        "198.51.100.23",
        serde_json::json!([
            login("ana", "$cookieless_user"),
            login("ana", "cku_0123456789abcdef0123"),
            login("$cookieless_user", "device-1"),
            login("bo", "device-2"),
        ]),
    )
    .await;
    let t = h.state.meta.identities("default").unwrap().unwrap();
    let people: Vec<&str> = t.persons.iter().map(|p| p.person.as_str()).collect();
    assert_eq!(people, ["ana", "bo"]);
    assert_eq!(t.aliases, [("device-2".to_owned(), "bo".to_owned())]);
    let kept = stored(&h, "properties").await;
    assert!(
        !kept
            .iter()
            .any(|p| p.contains("cookieless") || p.contains("cku_")),
        "{kept:?}"
    );
}

/// The click id of an advert is one click's, for months: beside an id of one
/// day, only that there was one is kept, which is what the channel needs.
#[tokio::test]
async fn a_daily_id_has_no_click_id_beside_it() {
    let h = harness();
    let landing = |id: &str, click: &str| {
        let mut e = view(id);
        e["properties"]["$current_url"] =
            format!("https://app.example.com/?gclid={click}&utm_term=sale").into();
        e["properties"]["$gclid"] = click.into();
        e["properties"]["$lang"] = "en".into();
        e
    };
    let batch = [
        landing("$cookieless", "click-1"),
        landing("$cookieless_user", "click-2"),
        landing("ana", "click-3"),
    ];
    send(&h, "198.51.100.23", serde_json::json!(batch)).await;
    let url = |click: &str| format!("https://app.example.com/?gclid={click}&utm_term=sale");
    assert_eq!(
        stored(&h, "url").await,
        BTreeSet::from([url("1"), url("click-3")])
    );
    let kept = stored(&h, "properties").await;
    assert!(kept.iter().all(|p| p.contains("\"$channel\":\"paid\"")));
    for (click, times) in [("click-1", 0), ("click-2", 0), ("click-3", 1)] {
        let with = kept.iter().filter(|p| p.contains(click)).count();
        assert_eq!(with, times, "{click}: {kept:?}");
    }
}

/// The browser sends no role, account or plan in the anonymous mode (D-295).
/// None is kept either when the app's own server gives one.
#[tokio::test]
async fn a_daily_id_has_no_role_account_or_plan_beside_it() {
    let h = harness();
    let made_up = format!("cku_{}", "0".repeat(20));
    let event = |id: &str| {
        let mut e = view(id);
        for name in ["$role", "$account", "$plan"] {
            e["properties"][name] = format!("{name} of {id}").into();
        }
        e
    };
    let ids = ["$cookieless", "$cookieless_user", made_up.as_str(), "ana"];
    send(&h, "198.51.100.23", serde_json::json!(ids.map(event))).await;
    assert_eq!(stored(&h, "distinct_id").await.len(), 3);
    for column in ["role", "account", "plan"] {
        let of_ana = BTreeSet::from([format!("${column} of ana")]);
        assert_eq!(stored(&h, column).await, of_ana, "{column}");
    }
}

/// Is the flag `half` on for `id`, asked from the address `ip`?
async fn half_is_on(h: &Harness, ip: Option<&str>, id: &str) -> bool {
    let mut req =
        Request::get(format!("/flags?key={}&distinct_id={id}", h.key)).header("user-agent", UA);
    if let Some(ip) = ip {
        req = req.header("x-forwarded-for", ip);
    }
    let resp = router(h.state.clone())
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    v["flags"].as_array().unwrap().iter().any(|f| f == "half")
}

#[tokio::test]
async fn the_flags_of_a_browser_that_keeps_no_id_hold_for_the_day() {
    let h = harness();
    let resp = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/flags/half")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"key":"half","enabled":true,"rollout":50}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let mut answers = BTreeSet::new();
    for n in 1..=24 {
        let ip = format!("198.51.100.{n}");
        let visitor = half_is_on(&h, Some(&ip), "$cookieless").await;
        assert_eq!(
            half_is_on(&h, Some(&ip), "$cookieless").await,
            visitor,
            "{ip}: again"
        );
        assert_eq!(
            half_is_on(&h, Some(&ip), "$cookieless_user").await,
            visitor,
            "{ip}: signed in"
        );
        answers.insert(visitor);
    }
    assert_eq!(answers.len(), 2, "half of them, not all or nobody");
    // No address to tell the browsers by: one answer for all, and it stays.
    let first = half_is_on(&h, None, "$cookieless").await;
    for _ in 0..8 {
        assert_eq!(half_is_on(&h, None, "$cookieless_user").await, first);
    }
}

/// The JSON that `uri` answers, after the events sent before it.
async fn read(h: &Harness, uri: &str) -> serde_json::Value {
    openlens_server::flush_now(&h.state).unwrap();
    let r = get(h, uri, None, true).await;
    assert_eq!(r.status(), StatusCode::OK, "{uri}");
    serde_json::from_str(&body_text(r).await).unwrap()
}

/// D-322: until the first anonymous user, the visitors of an app where
/// nobody signs in are its users, and no answer has a `population`. The
/// first one changes both at once: no number kept from before is shown.
#[tokio::test]
async fn the_first_anonymous_user_changes_who_counts_and_every_answer_says_so() {
    const BOARD: &str = "/api/projects/default/board";
    const AUDIENCE: &str = "/api/projects/default/audience";
    let h = harness();
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    let visitor = serde_json::json!([view("$cookieless")]);
    send(&h, "198.51.100.23", visitor.clone()).await;
    let board = read(&h, BOARD).await;
    assert_eq!(board["users"]["mau"], 1, "{}", board["users"]);
    assert_eq!(board["users"]["anonymous"], 0, "{}", board["users"]);
    let audience = read(&h, AUDIENCE).await;
    assert_eq!(audience["audience"]["users"], 1);
    for answer in [&board, &audience] {
        assert_eq!(answer.get("population"), None);
    }

    // The same browser signs in, and another one stays a visitor.
    send(
        &h,
        "198.51.100.23",
        serde_json::json!([view("$cookieless_user")]),
    )
    .await;
    send(&h, "198.51.100.24", visitor).await;
    let board = read(&h, BOARD).await;
    assert_eq!(board["users"]["mau"], 1, "{}", board["users"]);
    assert_eq!(board["users"]["anonymous"], 1, "{}", board["users"]);
    let audience = read(&h, AUDIENCE).await;
    assert_eq!(audience["audience"]["users"], 1);
    assert_eq!(audience["audience"]["all_visitors"], 2);
    let said = &board["population"];
    assert_eq!(said["people"], 0, "nobody shares detailed usage yet");
    assert_eq!(&audience["population"], said, "the same words everywhere");

    // And the page, in the words of the API.
    let owner = login_cookie(&h).await;
    let note = said["note"].as_str().unwrap();
    for page in [
        "/p/default/audience",
        "/p/default/audience/visitors",
        "/p/default/accounts",
        "/p/default/timeline",
        "/p/default",
    ] {
        let html = body_text(get(&h, page, Some(&owner), false).await).await;
        assert!(html.contains(note), "{page}: {note}");
    }
    // Not where nobody is counted.
    let html = body_text(get(&h, "/p/default/settings/alerts", Some(&owner), false).await).await;
    assert!(!html.contains(note));
}

/// An impact is asked with a body, its environment too: it says whom the
/// numbers of that environment stand for, not those of production.
#[tokio::test]
async fn an_impact_says_who_is_counted_in_its_own_environment() {
    let h = harness();
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    let mut ana = view("ana");
    ana["event"] = "$identify".into();
    let mut seen = view("ana");
    for e in [&mut ana, &mut seen] {
        e["session_id"] = "s1".into();
        e["properties"]["$environment"] = "staging".into();
    }
    let batch = serde_json::json!([ana, seen, view("$cookieless_user")]);
    send(&h, "198.51.100.23", batch).await;
    openlens_server::flush_now(&h.state).unwrap();
    for (env, people) in [("staging", 1), ("production", 0)] {
        let body = serde_json::json!({ "paths": ["src/a.rs"], "environment": env });
        let req = Request::post("/api/projects/default/impact")
            .header("authorization", "Bearer adm_test")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let r = router(h.state.clone()).oneshot(req).await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
        assert_eq!(v["environment"], env);
        assert_eq!(v["population"]["people"], people, "{env}: {v}");
    }
}

/// The answers that count nobody over several days, so nothing is said of
/// whom they count. A new one goes here, or in the `ANSWERS` of
/// `population.rs`.
const NOBODY: &[&str] = &[
    "agent-visitors",
    "ai-outcomes",
    "alert-channels",
    "alert-rule-history",
    "alerts",
    "announcements",
    "approvals",
    "board/estimate",
    "delivery",
    "dependencies",
    "environments",
    "events/summary",
    "feature-map",
    "feature-map/suggestions",
    "feature-map/versions",
    "findings",
    "flag-effects",
    "flags",
    "forms",
    "frictions",
    "incidents",
    "jobs",
    "journeys",
    "learnings",
    "live",
    "maintenance",
    "mood",
    "orders",
    "recordings",
    "replays",
    "runtime",
    "setup/activity",
    "setup/arrivals",
    "status",
    "status-page",
    "timeline",
    "unreadable",
    "uptime",
    "uptime/days",
    "uptime/report",
    "vitals",
];

/// Does `population` hold the numbers and the words of `said`? An answer can
/// say more about its own numbers after them.
fn says(population: &serde_json::Value, said: &serde_json::Value) -> bool {
    let note = |v: &serde_json::Value| v["note"].as_str().unwrap_or_default().to_owned();
    let mut same = population.clone();
    if note(population).starts_with(&note(said)) {
        same["note"] = said["note"].clone();
    }
    same == *said
}

/// Every answer of the API about a project says whom its numbers of people
/// stand for, or is known to have none.
#[tokio::test]
async fn every_answer_with_numbers_of_people_says_whom_they_count() {
    const MAP: &str = "features:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n";
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    let batch = serde_json::json!([view("$cookieless_user")]);
    send(&h, "198.51.100.23", batch).await;
    let said = read(&h, "/api/projects/default/board").await["population"].clone();
    assert_eq!(said["people"], 0, "{said}");

    let doc = openlens_server::openapi_document();
    let of_a_project = doc["paths"].as_object().unwrap().iter();
    let (mut with, mut without) = (Vec::new(), Vec::new());
    for (path, methods) in of_a_project {
        let Some(rest) = path.strip_prefix("/projects/{project}/") else {
            continue;
        };
        // An export is lines of events, not an answer.
        if methods.get("get").is_none() || rest.contains('{') || rest == "export" {
            continue;
        }
        let r = get(&h, &format!("/api/projects/default/{rest}"), None, true).await;
        let ok = r.status() == StatusCode::OK;
        let body = body_text(r).await;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) else {
            continue;
        };
        // Some need more than a project.
        if !ok {
            continue;
        }
        // The digest comes with its text, and says it beside its numbers.
        let numbers = if rest == "digest" { &v[rest] } else { &v };
        if says(&numbers["population"], &said) {
            with.push(rest);
        } else {
            without.push(rest);
        }
    }
    without.retain(|rest| !NOBODY.contains(rest));
    assert!(
        without.is_empty(),
        "nothing says whom they count: {without:?}"
    );
    let known: Vec<_> = with.iter().filter(|rest| NOBODY.contains(rest)).collect();
    assert!(known.is_empty(), "they say it, and are listed: {known:?}");
    assert!(with.len() >= 20, "{with:?}");

    // One page's map needs its path (#1438).
    let map = read(&h, "/api/projects/default/pages/map?path=/").await;
    assert!(says(&map["population"], &said), "{map}");
    assert_eq!(map["scroll"]["people"], 1, "{map}");
}
