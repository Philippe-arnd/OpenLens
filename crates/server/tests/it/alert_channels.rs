//! Alert channels (#800, D-128): an instance channel set once serves the
//! projects, counts as their setup's alert step and ends the onboarding
//! suggestion; only an admin token changes it; targets come back masked.

use super::*;

async fn call(
    h: &Harness,
    method: &str,
    uri: &str,
    token: &str,
    body: &str,
) -> (StatusCode, serde_json::Value) {
    let r = router(h.state.clone())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let s = r.status();
    let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
    (s, serde_json::from_slice(&b).unwrap_or_default())
}

fn suggested(setup: &serde_json::Value, key: &str) -> bool {
    setup["suggestions"]
        .as_array()
        .is_some_and(|s| s.iter().any(|x| x["key"] == key))
}

#[tokio::test]
async fn an_instance_channel_serves_every_project_and_its_target_is_never_shown() {
    let h = harness();
    let secret = "https://127.0.0.1/services/very-secret-path";
    let (_, v) = call(
        &h,
        "POST",
        "/api/tokens",
        "adm_test",
        r#"{"scope":"write"}"#,
    )
    .await;
    let write = v["token"].as_str().unwrap().to_owned();
    let body = serde_json::json!({ "target": secret, "label": "ops" }).to_string();
    let (s, _) = call(&h, "POST", "/api/alert-channels", &write, &body).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "an instance channel needs the admin scope"
    );

    let (_, before) = call(&h, "GET", "/api/setup", "adm_test", "").await;
    let (s, added) = call(&h, "POST", "/api/alert-channels", "adm_test", &body).await;
    assert_eq!(s, StatusCode::CREATED, "{added}");
    assert!(!added.to_string().contains("very-secret"), "{added}");
    let id = added["id"].as_i64().unwrap();

    let (s, listed) = call(
        &h,
        "GET",
        "/api/projects/default/alert-channels",
        &write,
        "",
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let ch = listed["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap();
    assert!(ch["inherited"] == true && ch["active"] == true, "{listed}");

    // One test, once: no answer from a private address, recorded.
    let uri = format!("/api/projects/default/alert-channels/{id}/test");
    let (s, tested) = call(&h, "POST", &uri, &write, "").await;
    assert_eq!(s, StatusCode::OK, "{tested}");
    assert!(
        tested["error"].is_string() && !tested.to_string().contains("very-secret"),
        "{tested}"
    );
    let (_, listed) = call(&h, "GET", "/api/alert-channels", "adm_test", "").await;
    assert!(!listed.to_string().contains("very-secret"), "{listed}");
    assert_eq!(listed["channels"][0]["log"][0]["rule"], "test");

    // The onboarding stops proposing alerts; the setup step is done.
    let (_, after) = call(&h, "GET", "/api/setup", "adm_test", "").await;
    assert!(suggested(&before, "alerts") && !suggested(&after, "alerts"));
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/settings/alerts", Some(&owner), false).await).await;
    assert!(
        page.contains("From the administration, used by every project")
            && !page.contains("very-secret")
    );

    // Replaced: the project's alerts no longer go to it.
    let (s, _) = call(
        &h,
        "PUT",
        "/api/projects/default/alert-channels/inherit",
        &write,
        r#"{"inherit":false}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, listed) = call(
        &h,
        "GET",
        "/api/projects/default/alert-channels",
        &write,
        "",
    )
    .await;
    assert_eq!(listed["inherit"], false);
    assert_eq!(listed["channels"][0]["active"], false);
    let audit = body_text(get(&h, "/api/audit", None, true).await).await;
    assert!(
        audit.contains("alert_channels.add") && !audit.contains("very-secret"),
        "{audit}"
    );
}

/// Removing a channel from the page is confirmed in its dialog (#681): a
/// bare post removes nothing; the dialog posts the typed word.
#[tokio::test]
async fn removing_a_channel_needs_its_confirmation() {
    let h = harness();
    let body = serde_json::json!({ "target": "my-app-alerts", "kind": "ntfy" }).to_string();
    let (s, added) = call(
        &h,
        "POST",
        "/api/projects/default/alert-channels",
        "adm_test",
        &body,
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{added}");
    let id = added["id"].as_i64().unwrap();
    let owner = login_cookie(&h).await;
    let remove = format!("/p/default/settings/alerts/channels/{id}/delete");
    let count = |h: &Harness| h.state.meta.alert_channels("default").unwrap().len();
    for body in ["", "confirm=delete"] {
        assert_eq!(
            post_form(&h, &remove, &owner, body).await,
            StatusCode::BAD_REQUEST,
            "{body}"
        );
    }
    assert_eq!(count(&h), 1);
    let page = body_text(
        get(
            &h,
            &format!("/p/default/settings/alerts?confirm=remove&item={id}"),
            Some(&owner),
            false,
        )
        .await,
    )
    .await;
    assert!(page.contains("class=\"shell\" inert"), "{page}");
    assert!(page.contains(&format!("action=\"{remove}\"")), "{page}");
    assert!(
        post_form(&h, &remove, &owner, "confirm=remove")
            .await
            .is_redirection()
    );
    assert_eq!(count(&h), 0);
}

/// A refused add comes back as the page (#1028 B2), not an error page:
/// the add dialog open, the error on the target, the label kept, the
/// target (a secret) not echoed, nothing added.
#[tokio::test]
async fn a_refused_channel_comes_back_in_its_open_dialog() {
    let h = harness();
    let owner = login_cookie(&h).await;
    for uri in [
        "/p/default/settings/alerts/channels",
        "/settings/alerts/channels",
    ] {
        let (status, html) = post_form_body(
            &h,
            uri,
            &owner,
            "target=has+secret+space&label=phone&format=",
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        let open = html
            .find("<dialog class=\"action-dialog\" id=\"add-channel\" popover open")
            .unwrap_or_else(|| panic!("{uri}: {html}"));
        let dialog = &html[open..open + html[open..].find("</dialog>").unwrap()];
        assert!(dialog.contains(&format!("action=\"{uri}\"")), "{uri}");
        assert!(dialog.contains("value=\"phone\""), "{uri}");
        assert!(html.contains("href=\"#channel-target\""), "{uri}");
        assert!(!html.contains("has secret space"), "{uri}");
    }
    assert!(h.state.meta.all_alert_channels().unwrap().is_empty());
}

/// A refusal about a field of the folded part (#1028 B2): Telegram without
/// its chat id opens *Key, chat id and headers*, marks the chat id field,
/// and keeps the header names typed, never their values.
#[tokio::test]
async fn a_missing_chat_id_marks_its_field_in_the_open_fold() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let (status, html) = post_form_body(
        &h,
        "/p/default/settings/alerts/channels",
        &owner,
        "target=https%3A%2F%2Fapi.telegram.org&format=telegram&key=123456%3AABCdef&chat_id=&headers=X-Team%3A+very-secret-value",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let open = html
        .find("<dialog class=\"action-dialog\" id=\"add-channel\" popover open")
        .unwrap();
    let dialog = &html[open..open + html[open..].find("</dialog>").unwrap()];
    assert!(dialog.contains("<details open>"), "{dialog}");
    let chat = &dialog[dialog.find("id=\"channel-chat\"").unwrap()..];
    let chat = &chat[..chat.find('>').unwrap()];
    assert!(chat.contains("aria-invalid=\"true\""), "{chat}");
    assert!(html.contains("href=\"#channel-chat\""));
    assert!(dialog.contains("X-Team: </textarea>"), "{dialog}");
    assert!(!html.contains("very-secret-value") && !html.contains("ABCdef"));
    assert!(h.state.meta.all_alert_channels().unwrap().is_empty());
}
