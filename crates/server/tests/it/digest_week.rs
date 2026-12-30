//! The week a digest covers over HTTP (#1444): asked by its Monday, refused
//! with the reason.

use chrono::{Datelike, Duration, NaiveDate, Utc};

use super::*;

/// Monday of this week.
fn monday() -> NaiveDate {
    let today = Utc::now().date_naive();
    today - Duration::days(i64::from(today.weekday().num_days_from_monday()))
}

#[tokio::test]
async fn a_digest_takes_a_monday_and_says_why_it_refuses_another_day() {
    let h = harness();
    let last = monday() - Duration::days(7);
    for route in ["/api/projects/default/digest", "/api/digest"] {
        let ask = async |week: String| {
            let r = get(&h, &format!("{route}?week={week}"), None, true).await;
            let status = r.status();
            let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
            (status, v)
        };
        for (day, why) in [
            (last + Duration::days(1), "must be a Monday"),
            (monday(), "is not over"),
            (last - Duration::days(7 * 12), "12 weeks at most"),
        ] {
            let (status, v) = ask(day.to_string()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{day}: {v}");
            assert!(v["message"].as_str().unwrap().contains(why), "{v}");
        }
        let (status, v) = ask(last.to_string()).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["digest"]["week"]["from"], last.to_string());
        assert_eq!(v["digest"]["week"]["past"], false);
        let old = last - Duration::days(7 * 11);
        let (status, v) = ask(old.to_string()).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["digest"]["week"]["past"], true);
        assert!(v["digest"]["alerts_open"].is_null(), "{v}");
        let md = v["markdown"].as_str().unwrap();
        assert!(md.contains("not kept for a past week"), "{md}");
    }
}

/// The page reads the week asked for, offers the others, and shows what was
/// written to an admin only; no answer of the API holds a text.
#[tokio::test]
async fn the_page_picks_its_week_and_shows_a_text_to_an_admin_only() {
    const SAID: &str = "I cannot sort by date any more";
    let h = harness();
    let last = monday() - Duration::days(7);
    let at = last.and_hms_opt(12, 0, 0).unwrap().and_utc().to_rfc3339();
    let batch = serde_json::json!({ "key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1", "session_id": "s1", "timestamp": at, "properties": {"$pathname": "/"}},
        {"event": "$feedback", "distinct_id": "u1", "session_id": "s1", "timestamp": at,
         "properties": {"$text": SAID, "$rating": 2}},
    ]});
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let owner = login_cookie(&h).await;
    let page = async |url: &str, who: &str| {
        let r = get(&h, url, Some(who), false).await;
        (r.status(), body_text(r).await)
    };
    let (status, html) = page("/p/default/digest", &owner).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(SAID), "{html}");
    assert!(
        html.contains(&format!("<option value=\"{last}\" selected>")),
        "{html}"
    );
    let before = last - Duration::days(7);
    let (status, html) = page(&format!("/p/default/digest?week={before}"), &owner).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        html.contains(&format!("<option value=\"{before}\" selected>")),
        "{html}"
    );
    assert!(!html.contains(SAID), "another week");
    let (status, html) = page(&format!("/p/default/digest?week={}", monday()), &owner).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(html.contains("is not over"), "{html}");

    let viewer = invite(
        &h,
        serde_json::json!({"email": "viewer\u{40}example.com", "role": "viewer"}),
    )
    .await;
    let (status, html) = page("/p/default/digest", &viewer).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !html.contains(SAID) && html.contains("rated 1 or 2"),
        "{html}"
    );
    let api = body_text(get(&h, "/api/projects/default/digest", None, true).await).await;
    assert!(!api.contains(SAID), "{api}");

    // A share link: no text, no picker, and the last full week whatever is
    // added to its address.
    let form = "scope=digest&days=30";
    let (_, made) = post_form_body(&h, "/p/default/settings/share", &owner, form).await;
    let token = made.split("/s/sh_").nth(1).unwrap();
    let token = token.split([' ', '<', '&', '"']).next().unwrap();
    let plain = body_text(get(&h, &format!("/s/sh_{token}"), None, false).await).await;
    let asked = format!("/s/sh_{token}?week={before}");
    assert_eq!(body_text(get(&h, &asked, None, false).await).await, plain);
    for never in [SAID, "<form", "<script", "/p/default"] {
        assert!(!plain.contains(never), "{never}: {plain}");
    }
}
