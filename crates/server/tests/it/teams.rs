//! Teams that grow (#1103): invitations, seats and team activation per
//! account, from `/capture` to the API and the pages.

use super::*;
use serde_json::{Value, json};

async fn capture(h: &Harness, events: Vec<Value>) {
    let body = json!({ "key": h.key, "batch": events }).to_string();
    let (status, _) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

async fn read(h: &Harness, uri: &str) -> Value {
    serde_json::from_str(&body_text(get(h, uri, None, true).await).await).unwrap()
}

async fn put_map(h: &Harness) {
    let r = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/feature-map")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(
                    "features:\n  - key: report\n    name: Report\n    entry: { routes: ['/report'] }\n    success: report_shared\n",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
}

fn ts(days: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339()
}

/// `n` members of `account`, one more each two days, the last one today.
fn members(account: &str, n: i64, extra: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for i in 0..n {
        let mut props = json!({"$account": account, "$pathname": "/"});
        for (k, v) in extra.as_object().unwrap() {
            props[k] = v.clone();
        }
        let who = format!("{account}{i}");
        let at = ts((n - 1 - i) * 2);
        out.push(
            json!({"event": "$identify", "distinct_id": who, "timestamp": at, "properties": props}),
        );
        out.push(json!({"event": "$pageview", "distinct_id": who, "timestamp": at, "properties": {"$account": account, "$pathname": "/"}}));
    }
    out
}

#[tokio::test]
async fn accounts_show_invitations_seats_and_how_far_the_team_got() {
    let h = harness();
    put_map(&h).await;
    let owner = login_cookie(&h).await;

    // Accounts, success events, but nothing about teams: nothing new.
    let mut events = members("plain", 3, &json!({}));
    events.push(json!({"event": "report_shared", "distinct_id": "plain0", "properties": {"$account": "plain"}}));
    capture(&h, events).await;
    let v = read(&h, "/api/projects/default/accounts").await;
    assert_eq!(v["accounts"].as_array().unwrap().len(), 1, "{v}");
    assert!(v["accounts"][0].get("team").is_none(), "{v}");
    assert!(v.get("invitations").is_none(), "{v}");
    let l = read(&h, "/api/projects/default/lifecycle").await;
    assert!(!l.to_string().contains("\"invited\""), "{l}");
    let page = body_text(get(&h, "/p/default/accounts", Some(&owner), false).await).await;
    assert!(
        page.contains("plain") && !page.contains("Invitations") && !page.contains("Seats"),
        "{page}"
    );

    // Acme pays 10 seats, sent 3 invitations; two were accepted. The
    // invitee's address comes along, and is not kept.
    let address = format!("new{}corp.example", '@');
    let mut events = members("acme", 4, &json!({"$seats": 10}));
    for i in 1..=3 {
        events.push(
            json!({"event": "invite_sent", "distinct_id": "acme0", "timestamp": ts(5),
            "properties": {"$account": "acme", "invite_id": format!("i{i}"), "email": address}}),
        );
    }
    for i in 2..=3 {
        // Without its account: the invitation's id gives it.
        events.push(
            json!({"event": "invite_accepted", "distinct_id": format!("acme{i}"),
            "properties": {"invite_id": format!("i{i}")}}),
        );
    }
    events.push(json!({"event": "report_shared", "distinct_id": "acme1", "properties": {"$account": "acme"}}));
    // A small account invites too: counted in the total, never named.
    events.extend(members("duo", 2, &json!({})));
    events.push(json!({"event": "invite_sent", "distinct_id": "duo0", "properties": {"$account": "duo", "invite_id": "d1"}}));
    capture(&h, events).await;

    let v = read(&h, "/api/projects/default/accounts").await;
    let acme = v["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["account"] == "acme")
        .unwrap_or_else(|| panic!("{v}"));
    let team = &acme["team"];
    assert_eq!(
        team["invitations"],
        json!({"sent": 3, "accepted": 2, "accepted_of_sent": 2}),
        "{v}"
    );
    assert_eq!(team["seats"], json!({"used": 4, "paid": 10}), "{v}");
    assert_eq!(team["reached_success"], 1, "{v}");
    assert!(team["days_to_three_members"].as_f64().unwrap() > 0.0, "{v}");
    assert_eq!(v["invitations"]["sent"], 4, "{v}");
    assert!(!v.to_string().contains("duo"), "{v}");

    let l = read(&h, "/api/projects/default/lifecycle").await;
    let stage = |key: &str| -> Option<i64> {
        l["total"]["stages"]
            .as_array()?
            .iter()
            .find(|s| s["key"] == key)?["people"]
            .as_i64()
    };
    assert_eq!(stage("invited"), Some(2), "{l}");
    assert!(stage("invited") < stage("account"), "{l}");

    let page = body_text(get(&h, "/p/default/accounts", Some(&owner), false).await).await;
    let section = &page[page.find(r#"id="acc-h""#).unwrap()..];
    assert!(
        section.contains("acme")
            && section.contains("3 sent, 2 accepted")
            && section.contains("4 used by its known users, 10 paid")
            && section.contains("all accounts together: 4 sent")
            && !section.contains("duo"),
        "{section}"
    );

    // The address is nowhere in what was stored.
    let sql = json!({"sql": "SELECT properties FROM events WHERE event = 'invite_sent'"});
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/api/projects/default/sql")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(sql.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let stored = body_text(r).await;
    assert!(
        stored.contains("i1") && !stored.contains("corp.example"),
        "{stored}"
    );
}
