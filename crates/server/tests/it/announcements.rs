//! Status announcements (#562): who may post them, the order of their
//! updates in the API, and posted markup shown as text on the Uptime page.

use super::*;

async fn call(
    h: &Harness,
    method: &str,
    uri: &str,
    token: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let r = router(h.state.clone())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let s = r.status();
    let b = axum::body::to_bytes(r.into_body(), 1 << 22).await.unwrap();
    (s, serde_json::from_slice(&b).unwrap_or_default())
}

async fn token(h: &Harness, scope: &str) -> String {
    let (s, v) = call(
        h,
        "POST",
        "/api/tokens",
        "adm_test",
        serde_json::json!({"scope": scope, "projects": ["default"]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    v["token"].as_str().unwrap().to_owned()
}

const LIST: &str = "/api/projects/default/announcements";

#[tokio::test]
async fn a_write_token_posts_updates_in_order_and_readers_only_read() {
    let h = harness();
    let read = token(&h, "read").await;
    let write = token(&h, "write").await;
    let post = serde_json::json!({"title": "Exports are slow", "level": "degraded",
        "body": "<script>alert(1)</script> details: https://example.com/status."});
    assert_eq!(
        call(&h, "POST", LIST, &read, post.clone()).await.0,
        StatusCode::FORBIDDEN,
        "a read token cannot post"
    );
    let (s, a) = call(&h, "POST", LIST, &write, post).await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    let id = a["id"].as_i64().unwrap();
    for state in ["investigating", "identified", "resolved"] {
        let uri = format!("{LIST}/{id}/updates");
        let body = serde_json::json!({"state": state, "body": format!("now {state}")});
        assert_eq!(call(&h, "POST", &uri, &write, body).await.0, StatusCode::OK);
    }
    let (s, l) = call(&h, "GET", LIST, &read, serde_json::Value::Null).await;
    assert_eq!(s, StatusCode::OK);
    let got = l["announcements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == id)
        .unwrap();
    let states: Vec<&str> = got["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["investigating", "identified", "resolved"]);
    assert_eq!(got["level"], "resolved", "a resolved update resolves it");
    assert!(got["ends_at"].is_i64());
    // An unknown announcement is a 404, not a 500.
    let (s, _) = call(
        &h,
        "POST",
        &format!("{LIST}/999999/updates"),
        &write,
        serde_json::json!({"state": "identified", "body": "x"}),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let audited = h.state.meta.audit_log(50).unwrap();
    assert!(
        audited
            .iter()
            .filter(|e| e.3.starts_with("announcement."))
            .count()
            >= 4
    );

    // A viewer reads them on Uptime, as text, and cannot post.
    let viewer = invite(
        &h,
        serde_json::json!({"email": "viewer@example.com", "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let page = body_text(get(&h, "/p/default/uptime?more=1", Some(&viewer), false).await).await;
    assert!(page.contains("Exports are slow"));
    assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!page.contains("<script>alert(1)"));
    assert!(page.contains("href=\"https://example.com/status\""));
    assert_eq!(
        post_form(
            &h,
            "/p/default/uptime/announcements",
            &viewer,
            "title=Mine&level=information"
        )
        .await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn posted_markup_never_reaches_the_page_as_markup() {
    let h = harness();
    let mut accepted = 0;
    for t in openlens_testkit::hostile_texts() {
        let title: String = t.chars().take(100).collect();
        let body = serde_json::json!({"title": format!("T {title}"), "body": t});
        let (s, _) = call(&h, "POST", LIST, "adm_test", body).await;
        assert!(
            s == StatusCode::CREATED || s == StatusCode::UNPROCESSABLE_ENTITY,
            "{t:?}: {s}"
        );
        accepted += usize::from(s == StatusCode::CREATED);
    }
    assert!(accepted > 3, "plain markup is accepted as text");
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/uptime?more=1", Some(&owner), false).await).await;
    for raw in [
        "<script>alert",
        "<img src=x",
        "<svg onload",
        "href=\"javascript:",
    ] {
        assert!(!page.contains(raw), "{raw} reached the page");
    }
    // The owner writes from the page: the form posts the command.
    let s = post_form(
        &h,
        "/p/default/uptime/announcements",
        &owner,
        "title=Deploying+v2.3&level=information&components=production&pinned=on",
    )
    .await;
    assert!(s.is_redirection(), "{s}");
    let (_, l) = call(&h, "GET", LIST, "adm_test", serde_json::Value::Null).await;
    assert!(l["pinned"].is_i64(), "the pinned notice is listed: {l}");
}

#[tokio::test]
async fn an_open_incident_is_offered_an_update_and_a_closed_one_a_resolution() {
    let h = harness();
    let now = chrono::Utc::now().timestamp();
    let inc = h
        .state
        .meta
        .start_incident("default", "down", now - 120, "HTTP 502")
        .unwrap();
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/uptime", Some(&owner), false).await).await;
    assert!(page.contains(&format!("/uptime/announcements/new?incident={inc}")));
    let (s, a) = call(
        &h,
        "POST",
        LIST,
        "adm_test",
        serde_json::json!({"title": "Down", "level": "outage", "incident": inc, "state": "investigating"}),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    h.state.meta.end_incident(inc, now).unwrap();
    let page = body_text(get(&h, "/p/default/uptime", Some(&owner), false).await).await;
    let close = format!("/uptime/announcements/{}/close", a["id"]);
    assert!(page.contains(&close), "Mark resolved is proposed");
    // The probe closing the incident did not close the announcement.
    let (_, l) = call(&h, "GET", LIST, "adm_test", serde_json::Value::Null).await;
    assert_eq!(l["announcements"][0]["level"], "outage");
    assert_eq!(l["offers"][0]["kind"], "mark_resolved");
}

#[tokio::test]
async fn deleting_an_announcement_needs_its_confirmation() {
    let h = harness();
    let (s, a) = call(
        &h,
        "POST",
        LIST,
        "adm_test",
        serde_json::json!({"title": "Maintenance tonight", "level": "information"}),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let id = a["id"].as_i64().unwrap();
    let owner = login_cookie(&h).await;
    let listed = |l: &serde_json::Value| {
        l["announcements"]
            .as_array()
            .is_some_and(|v| v.iter().any(|x| x["id"] == id))
    };
    // The page's Delete opens the dialog; the page behind it is inert.
    let page = format!("/p/default/uptime/announcements/{id}");
    let edit = body_text(get(&h, &page, Some(&owner), false).await).await;
    // Its *Write an update* dialog (#1028 B2) is not the confirmation.
    let confirm = "<dialog class=\"dialog\"";
    assert!(edit.contains("?confirm=delete") && !edit.contains(confirm));
    let open = format!("{page}?confirm=delete");
    let dialog = body_text(get(&h, &open, Some(&owner), false).await).await;
    assert!(dialog.contains(confirm) && dialog.contains("class=\"shell\" inert"));
    // A post without the typed word, or with another word, deletes nothing.
    let delete = format!("{page}/delete");
    for body in ["", "confirm=", "confirm=yes"] {
        let s = post_form(&h, &delete, &owner, body).await;
        assert!(s.is_client_error(), "{body:?}: {s}");
        let (_, l) = call(&h, "GET", LIST, "adm_test", serde_json::Value::Null).await;
        assert!(listed(&l), "{body:?} deleted it");
    }
    let s = post_form(&h, &delete, &owner, "confirm=delete").await;
    assert!(s.is_redirection(), "{s}");
    let (_, l) = call(&h, "GET", LIST, "adm_test", serde_json::Value::Null).await;
    assert!(!listed(&l), "the confirmed delete deletes it");
}

/// The start and the end of a deploy are typed in one's own time: `?tz=`
/// gives the zone, for an announcement as for a maintenance window.
#[tokio::test]
async fn a_planned_time_is_read_in_the_zone_of_the_request() {
    const WINDOWS: &str = "/api/projects/default/maintenance";
    const AHEAD: i64 = 14 * 3600;
    let h = harness();
    let day = chrono::Utc::now() + chrono::Duration::days(3);
    let at = |time: &str| day.format(&format!("%Y-%m-%d {time}")).to_string();
    let utc = day
        .date_naive()
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp();
    let window = serde_json::json!({"text": "Deploying",
        "start": at("12:00"), "end": at("13:00")});
    // A window has no title, and a field it does not know is refused.
    let mut announced = window.clone();
    announced["title"] = "Deploying".into();
    let zone = "?tz=Pacific/Kiritimati";
    for (uri, deploy, change, start, end) in [
        (LIST, announced, "", "starts_at", "ends_at"),
        (WINDOWS, window, "/extend", "start", "end"),
    ] {
        let (s, a) = call(&h, "POST", uri, "adm_test", deploy.clone()).await;
        assert_eq!(s, StatusCode::CREATED, "{a}");
        assert_eq!(a[start], utc, "without a zone: UTC");
        let (s, a) = call(
            &h,
            "POST",
            &format!("{uri}{zone}"),
            "adm_test",
            deploy.clone(),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED, "{a}");
        assert_eq!(a[start], utc - AHEAD);
        assert_eq!(a[end], utc + 3600 - AHEAD);
        let one = format!("{uri}/{}{change}", a["id"]);
        let later = serde_json::json!({"end": at("14:00")});
        let method = if change.is_empty() { "PATCH" } else { "POST" };
        let (s, a) = call(
            &h,
            method,
            &format!("{one}{zone}"),
            "adm_test",
            later.clone(),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{a}");
        assert_eq!(a[end], utc + 2 * 3600 - AHEAD);
        // Read in UTC, the time would be hours away from the one meant.
        for (method, uri, body) in [("POST", uri, &deploy), (method, one.as_str(), &later)] {
            let uri = format!("{uri}?tz=Paris");
            let (s, a) = call(&h, method, &uri, "adm_test", body.clone()).await;
            assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{a}");
        }
    }
}
