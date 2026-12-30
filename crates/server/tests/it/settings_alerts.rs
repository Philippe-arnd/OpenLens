//! *Project settings*, Alerts (#1420): a line changes its own settings.

use super::*;

const PAGE: &str = "/p/default/settings/alerts";

async fn settings(h: &Harness) -> serde_json::Value {
    let body = body_text(get(h, "/api/projects/default/alerts", None, true).await).await;
    serde_json::from_str(&body).unwrap()
}

/// Two people have the page open. Each turns something else.
#[tokio::test]
async fn a_switch_leaves_what_somebody_else_changed() {
    let h = harness();
    let owner = login_cookie(&h).await;
    for body in [
        "cert=off",
        "quiet_start=22&quiet_end=7",
        "down=off",
        "down_wait=9&health_path=",
    ] {
        let status = post_form(&h, PAGE, &owner, body).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    }
    let now = settings(&h).await;
    assert_eq!(now["cert"], false, "{now}");
    assert_eq!(now["down"], false, "{now}");
    assert_eq!(now["quiet"], serde_json::json!([22, 7]), "{now}");
    assert_eq!(
        (&now["down_wait"], &now["health_path"]),
        (&9.into(), &"/".into())
    );
    assert_eq!(
        (&now["budget_spent"], &now["email"]),
        (&true.into(), &true.into())
    );
}

#[tokio::test]
async fn a_refused_line_comes_back_open_and_changes_nothing() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let before = settings(&h).await;
    for (body, line, field) in [
        ("down_wait=90&health_path=%2Fa", "down", "alerts-down_wait"),
        ("down_wait=x&health_path=%2Fa", "down", "alerts-down_wait"),
        (
            "down_wait=3&health_path=a%20b",
            "down",
            "alerts-health_path",
        ),
        ("quiet_start=22&quiet_end=", "quiet", ""),
    ] {
        let (status, html) = post_form_body(&h, PAGE, &owner, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        let open = &html[html.find(&format!("id=\"line-{line}\"")).unwrap()..];
        let open = &open[..open.find("</form>").unwrap()];
        assert!(open.contains("error-summary"), "{body}: {open}");
        assert!(
            open.contains(&format!("href=\"#{field}\"")) || field.is_empty(),
            "{body}"
        );
    }
    assert_eq!(settings(&h).await, before);
}

/// The test comes back to the tab, which says what happened.
#[tokio::test]
async fn a_test_names_each_channel_that_failed() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let test = format!("{PAGE}/test");
    let after = |uri: String| {
        let (h, owner) = (&h, &owner);
        async move { body_text(get(h, &uri, Some(owner), false).await).await }
    };
    let none = after(location(&h, &test, &owner).await).await;
    assert!(none.contains("Nothing was sent: no channel is set"));
    // No answer comes from a private address.
    let add = "target=https%3A%2F%2F127.0.0.1%2Fhook&label=duty";
    post_form(&h, &format!("{PAGE}/channels"), &owner, add).await;
    let html = after(location(&h, &test, &owner).await).await;
    assert!(html.contains("not delivered everywhere"));
    let said = &html[html.find("class=\"said").unwrap()..];
    assert!(said[..said.find("</p>").unwrap()].contains("duty"));
}

/// Where a form sends the reader.
async fn location(h: &Harness, uri: &str, cookie: &str) -> String {
    let r = router(h.state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("cookie", cookie)
                .header("origin", "http://localhost:8686")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::SEE_OTHER);
    let to = r.headers()["location"].to_str().unwrap();
    to.split('#').next().unwrap().to_owned()
}
