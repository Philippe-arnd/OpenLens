//! What the list pages of UI v4 read, through the API and the agent tools.

use super::agent_views::over_mcp;
use super::environments::api;
use super::*;

/// Send `events` (name, person, session, minutes ago, properties).
pub(super) async fn send(h: &Harness, events: &[(&str, &str, &str, i64, serde_json::Value)]) {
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
    let (status, _) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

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
