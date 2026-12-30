//! *Going quiet* on the Churn page (#1353): who is listed, and the flag that
//! is refused.

use super::*;

/// An `$identify` alone is not an activity: each visit has its page view.
fn visit(name: &str, user: &str, days: i64) -> serde_json::Value {
    let at = chrono::Utc::now() - chrono::Duration::days(days) - chrono::Duration::seconds(2);
    serde_json::json!({
        "event": name, "distinct_id": user, "session_id": format!("s-{user}-{days}"),
        "timestamp": at.to_rfc3339(), "properties": { "$role": "member" },
    })
}

/// ann was last here ten days ago; bob too, and he came back just now.
async fn planted() -> Harness {
    let h = harness();
    let events: Vec<_> = [
        ("ann", 12),
        ("ann", 10),
        ("bob", 12),
        ("bob", 10),
        ("bob", 0),
    ]
    .into_iter()
    .flat_map(|(who, days)| [visit("$identify", who, days), visit("$pageview", who, days)])
    .collect();
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, v) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
    h
}

fn lists(html: &str, who: &str) -> bool {
    html.contains(&format!("class=\"lline\" href=\"/p/default/people/{who}\""))
}

#[tokio::test]
async fn somebody_back_today_is_not_quiet() {
    let h = planted().await;
    let cookie = login_cookie(&h).await;
    let page = |query: &'static str| {
        let (h, cookie) = (&h, &cookie);
        async move {
            let uri = format!("/p/default/churn{query}");
            body_text(get(h, &uri, Some(cookie), false).await).await
        }
    };
    let all = page("").await;
    assert!(lists(&all, "ann") && lists(&all, "bob"), "{all}");
    let quiet = page("?idle_days=5").await;
    assert!(lists(&quiet, "ann") && !lists(&quiet, "bob"), "{quiet}");
    assert!(quiet.contains("2 active days of 28"), "{quiet}");
}

/// The page comes back with its dialog open and the reason inside, and
/// nothing is made.
#[tokio::test]
async fn a_refused_flag_says_why_in_its_dialog() {
    let h = planted().await;
    let cookie = login_cookie(&h).await;
    for (form, why) in [
        ("holdout=30", "Say who to list"),
        ("holdout=80&idle_days=5", "Give a share between 0 and 50."),
        ("holdout=30&idle_days=60", "No user passes these limits"),
    ] {
        let uri = "/p/default/churn/audience";
        let (status, html) = post_form_body(&h, uri, &cookie, form).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{form}");
        let at = html.find("id=\"quiet-flag\"").unwrap();
        let dialog = &html[at..at + html[at..].find("</dialog>").unwrap()];
        assert!(dialog.contains(" open") && dialog.contains(why), "{dialog}");
    }
    let flags = openlens_server::flags_for_tests(&h.state, "default").await;
    assert!(flags.iter().all(|f| !f.key.starts_with("win-back-")));
}
