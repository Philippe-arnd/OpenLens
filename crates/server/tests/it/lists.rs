//! What the list pages of UI v4 read, through the API and the agent tools.

use super::agent_views::over_mcp;
use super::environments::api;
use super::*;

/// Send `events` (name, person, session, minutes ago, properties).
pub(super) async fn send(h: &Harness, events: &[(&str, &str, &str, i64, serde_json::Value)]) {
    send_from(h, None, events).await;
}

/// The same, from the browser `ua` names: the server reads it there, and
/// takes no name the client gives.
async fn send_from(
    h: &Harness,
    ua: Option<&str>,
    events: &[(&str, &str, &str, i64, serde_json::Value)],
) {
    let now = chrono::Utc::now();
    let batch: Vec<_> = events
        .iter()
        .map(|(event, who, session, mins, props)| {
            serde_json::json!({
                "event": event, "distinct_id": who, "session_id": session, "properties": props,
                "timestamp": (now - chrono::Duration::minutes(*mins)).to_rfc3339(),
            })
        })
        .collect();
    let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
    capture_from(h, ua, body).await;
}

/// `body`, received from the browser `ua` names, and stored.
pub(super) async fn capture_from(h: &Harness, ua: Option<&str>, body: String) {
    let mut req = Request::post("/capture").header("content-type", "application/json");
    if let Some(ua) = ua {
        req = req.header("user-agent", ua);
    }
    let sent = router(h.state.clone()).oneshot(req.body(Body::from(body)).unwrap());
    assert_eq!(sent.await.unwrap().status(), StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

pub(super) const FIREFOX: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";
const CHROME: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";

/// A token that only reads, for the agent tools.
pub(super) fn reader(h: &Harness) -> String {
    let made = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER);
    made.unwrap().1
}

/// `pages.list`: as before without parameters, and each of the new ones.
#[tokio::test]
async fn the_pages_are_counted_in_all_searched_and_ordered() {
    const LIST: &str = "/api/projects/default/pages";
    let h = harness();
    let map = "features:\n  - key: notes\n    name: Notes\n    entry: { routes: ['/notes/*'] }\n";
    crate::voice::put_map(&h, map).await;
    let page = |p: String| serde_json::json!({ "$pathname": p });
    let mut events = Vec::new();
    // Twenty pages, each viewed once more than the next.
    for i in 0..20 {
        for n in 0..(20 - i) {
            events.push(("$pageview", "u1", "s1", n + 1, page(format!("/p{i:02}"))));
        }
    }
    // Few views, the most people.
    for who in ["a", "b", "c"] {
        events.push(("$pageview", who, who, 3, page("/notes/New".into())));
    }
    send(&h, &events).await;

    let (status, v) = api(&h, "GET", LIST, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let paths = |v: &serde_json::Value| -> Vec<String> {
        let all = v["pages"].as_array().unwrap();
        all.iter()
            .map(|p| p["path"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!((paths(&v).len(), &v["total"]), (15, &21.into()));
    assert_eq!(paths(&v)[0], "/p00");
    let first = &v["pages"][0];
    assert!(
        first.get("fast").is_none() && first.get("recorded").is_none(),
        "nothing measured or recorded is absent, not 0: {first}"
    );

    let get = async |q: &str| api(&h, "GET", &format!("{LIST}?{q}"), None).await.1;
    let people = get("sort=people&limit=1").await;
    assert_eq!(paths(&people), ["/notes/New"]);
    assert_eq!(people["total"], 21, "the total does not follow the limit");
    assert_eq!(people["pages"][0]["feature"], "notes");
    let found = get("search=notes/new").await;
    assert_eq!((paths(&found).len(), &found["total"]), (1, &1.into()));
    assert_eq!(get("limit=100&days=1").await["total"], 21);
    assert_eq!(
        paths(&get("sort=path&limit=2").await),
        ["/notes/New", "/p00"]
    );
    let none = get("search=nowhere").await;
    assert_eq!((paths(&none).len(), &none["total"]), (0, &0.into()));

    let args = serde_json::json!({"sort": "people", "limit": 1});
    let mcp = over_mcp(&h, &reader(&h), "pages", args).await;
    assert_eq!(paths(&mcp), ["/notes/New"]);
    for wrong in ["days=0", "days=91", "limit=101", "sort=best", "days=x"] {
        let (status, _) = api(&h, "GET", &format!("{LIST}?{wrong}"), None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    }
}

/// `explore.forms`: the place of each field, and the days read.
#[tokio::test]
async fn the_fields_of_a_form_have_their_place() {
    const LIST: &str = "/api/projects/default/forms";
    let h = harness();
    let field = |name: &str| serde_json::json!({"$pathname": "/join", "$form": "join", "$field": name, "$ms": 100});
    let mut events = Vec::new();
    for who in ["a", "b"] {
        events.push(("$field", who, who, 30, field("name")));
        events.push(("$field", who, who, 29, field("email")));
    }
    // Before the last day only.
    events.push(("$field", "old", "old", 3 * 1440, field("name")));
    send(&h, &events).await;
    let (status, v) = api(&h, "GET", LIST, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let fields = v["forms"][0]["fields"].as_array().unwrap();
    // The most left at first, as before.
    let named: Vec<_> = fields
        .iter()
        .map(|f| (&f["name"], &f["position"]))
        .collect();
    assert_eq!(
        named,
        [(&"email".into(), &2.into()), (&"name".into(), &1.into())]
    );
    assert_eq!(v["forms"][0]["starts"], 3);
    let (_, day) = api(&h, "GET", &format!("{LIST}?days=1"), None).await;
    assert_eq!(day["forms"][0]["starts"], 2);
    let args = serde_json::json!({"days": 1});
    let mcp = over_mcp(&h, &reader(&h), "forms", args).await;
    assert_eq!(mcp, day);
    let (status, _) = api(&h, "GET", &format!("{LIST}?days=400"), None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// `events.summary`: the filters of the Events page, through the API and the
/// agent tool, and in the address of the page.
#[tokio::test]
async fn the_events_are_counted_with_the_filters_of_their_page() {
    const SUMMARY: &str = "/api/projects/default/events/summary";
    let h = harness();
    let page = |p: &str| serde_json::json!({ "$pathname": p });
    let none = serde_json::json!({});
    let ana = [
        ("$pageview", "ana", "s1", 30, page("/home")),
        ("saved", "ana", "s1", 29, none.clone()),
    ];
    send_from(&h, Some(FIREFOX), &ana).await;
    let ben = [
        ("$pageview", "ben", "s2", 28, page("/team")),
        ("saved", "ben", "s2", 27, none.clone()),
        ("saved", "ben", "s2", 26, none),
    ];
    send_from(&h, Some(CHROME), &ben).await;
    let get = async |q: &str| api(&h, "GET", &format!("{SUMMARY}?{q}"), None).await;
    for (q, n) in [
        ("", 5),
        ("event=saved", 3),
        ("person=ana", 2),
        ("path=/team", 1),
        ("family=page", 2),
        ("browser=Chrome", 3),
        ("search=saved", 3),
        ("search=ben", 3),
        ("search=/ho", 1),
        ("event=saved&browser=Firefox&days=7", 1),
        ("role=nobody", 0),
    ] {
        let (status, v) = get(q).await;
        assert_eq!(status, StatusCode::OK, "{q}: {v}");
        assert_eq!(v["total"], n, "{q}: {v}");
    }
    for wrong in ["days=0", "days=91", "days=x", "family=nothing"] {
        let status = get(wrong).await.0;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    }
    let args = serde_json::json!({"search": "saved", "browser": "Chrome", "days": 7});
    let mcp = over_mcp(&h, &reader(&h), "events_summary", args).await;
    assert_eq!(mcp["total"], 2, "{mcp}");
}

/// `explore.person`: what one person did over the days asked, with what they
/// did before they signed in.
#[tokio::test]
async fn a_person_has_their_days_and_the_visits_before_the_sign_in() {
    const ANA: &str = "/api/projects/default/people/ana";
    let h = harness();
    let page = serde_json::json!({"$pathname": "/"});
    let link = serde_json::json!({"$anon_distinct_id": "device-1"});
    send(
        &h,
        &[
            ("$pageview", "device-1", "s1", 2 * 1440, page.clone()),
            ("$identify", "ana", "s2", 60, link),
            ("$pageview", "ana", "s2", 59, page),
            ("$error", "ana", "s2", 58, serde_json::json!({})),
        ],
    )
    .await;
    let (status, v) = api(&h, "GET", ANA, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let activity = &v["activity"];
    assert_eq!(activity["sessions"], 2, "{activity}");
    assert_eq!(activity["sessions_with_errors"], 1);
    let came = |v: &serde_json::Value| {
        let days = v["days"].as_array().unwrap();
        days.iter().filter(|d| d["active"] == true).count()
    };
    assert_eq!(came(activity), 2);
    let args = serde_json::json!({"distinct_id": "ana", "days": 1});
    let mcp = over_mcp(&h, &reader(&h), "user_timeline", args).await;
    assert_eq!(mcp["activity"]["sessions"], 1);
    for wrong in ["days=0", "days=91", "days=x"] {
        let (status, _) = api(&h, "GET", &format!("{ANA}?{wrong}"), None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    }
}
