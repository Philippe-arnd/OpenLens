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
