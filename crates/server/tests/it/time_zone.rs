//! Times and days in the reader's browser zone (#858, D-137).

use super::*;

/// #858: the same stored event lands on the reader's own day. 23:30 UTC
/// three days ago is already the next day at UTC+14 (Pacific/Kiritimati):
/// the browser's `tz` cookie moves it across midnight, UTC does not.
#[tokio::test]
async fn an_event_lands_on_the_readers_own_day() {
    let h = harness();
    let at = (chrono::Utc::now() - chrono::Duration::days(3))
        .date_naive()
        .and_hms_opt(23, 30, 0)
        .unwrap()
        .and_utc();
    let body = serde_json::json!({"key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1", "timestamp": at.to_rfc3339(),
         "properties": {"$pathname": "/"}}
    ]});
    post(&h, "/capture", body.to_string().into_bytes(), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let cookie = login_cookie(&h).await;
    let read = |zone: &'static str| {
        let cookie = format!("{cookie}; tz={zone}");
        let h = &h;
        async move {
            let page = get(h, "/p/default/events", Some(&cookie), false).await;
            let body = axum::body::to_bytes(page.into_body(), 1 << 22)
                .await
                .unwrap();
            String::from_utf8_lossy(&body).into_owned()
        }
    };
    // The events list groups rows under their day (`<time datetime=day>`).
    let day = |z: chrono_tz::Tz| {
        let d = at.with_timezone(&z).format("%Y-%m-%d").to_string();
        (format!("datetime=\"{d}\""), d)
    };
    let (utc, utc_day) = day(chrono_tz::UTC);
    let (far, far_day) = day(chrono_tz::Pacific::Kiritimati);
    assert!(far_day > utc_day, "{far_day} is after {utc_day}");
    let in_utc = read("UTC").await;
    let in_far = read("Pacific/Kiritimati").await;
    assert!(in_utc.contains(&utc) && !in_utc.contains(&far), "{in_utc}");
    assert!(in_far.contains(&far) && !in_far.contains(&utc), "{in_far}");
}
