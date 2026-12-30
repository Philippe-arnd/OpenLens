//! *AI* in the administration (#1426): one line saved at a time, and the
//! choices of the projects.

use super::*;

/// A server that lists two models and answers; it keeps the keys it saw.
async fn provider() -> (String, Arc<Mutex<Vec<String>>>) {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = seen.clone();
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        axum::routing::post(move |h: axum::http::HeaderMap| async move {
            let key = h
                .get("authorization")
                .map(|v| v.to_str().unwrap().to_owned());
            kept.lock().unwrap().push(key.unwrap_or_default());
            axum::Json(serde_json::json!({
                "choices": [{"finish_reason": "stop", "message": {"content": "OK"}}]
            }))
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (base, seen)
}

async fn save(h: &Harness, owner: &str, form: &str) -> (StatusCode, String) {
    post_form_body(h, "/settings/ai", owner, form).await
}

fn stored(h: &Harness, key: &str) -> String {
    h.state.meta.setting(key).unwrap().unwrap_or_default()
}

#[tokio::test]
async fn a_line_changes_only_what_it_shows() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let (base, seen) = provider().await;
    let server = |base: &str, more: &str| {
        format!(
            "line=server&preset=custom&provider=openai-compatible&base_url={base}&model=m1{more}"
        )
    };
    // Nothing to give a model or a key to yet.
    for form in ["line=model&model=m2", "line=key&key=sk-1"] {
        let (s, page) = save(&h, &owner, form).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(page.contains("Set the server first"), "{page}");
    }
    let (s, page) = save(&h, &owner, &server(&base, "&key=sk-1")).await;
    assert_eq!(s, StatusCode::OK, "{page}");

    let (s, page) = save(&h, &owner, "line=model&model=m2&fast_model=small").await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(stored(&h, "ai_model"), "m2");
    assert_eq!(stored(&h, "ai_base_url"), base);
    let (s, page) = save(&h, &owner, "action=test").await;
    assert_eq!(s, StatusCode::OK, "{page}");

    // An address sent with the key line is not used: the key goes to the
    // server that is saved.
    let form = "line=key&key=sk-2&base_url=http://elsewhere.example";
    let (s, page) = save(&h, &owner, form).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert!(!page.contains("sk-2"));
    assert_eq!(stored(&h, "ai_base_url"), base);
    assert_eq!(stored(&h, "ai_fast_model"), "small");
    let (s, page) = save(&h, &owner, "action=test").await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(*seen.lock().unwrap(), ["Bearer sk-1", "Bearer sk-2"]);
    let (s, page) = save(&h, &owner, "line=key&key=").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("Paste the new key"), "{page}");

    // Another server: neither the key nor the fast model follows.
    let (s, page) = save(&h, &owner, &server("http://127.0.0.1:9/v1", "")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(page.contains("without the previous key"), "{page}");
    assert_eq!(stored(&h, "ai_fast_model"), "");
    assert_eq!(stored(&h, "ai_key"), "");
}

#[tokio::test]
async fn a_refused_line_stays_open_with_what_was_typed() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let form = "line=server&preset=custom&provider=openai-compatible&base_url=ftp://typed.example&key=sk-typed";
    let (s, page) = save(&h, &owner, form).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("ftp://typed.example") && !page.contains("sk-typed"));
    assert!(page.contains("error-summary"), "{page}");
    assert_eq!(stored(&h, "ai_provider"), "");
}

#[tokio::test]
async fn the_choices_of_a_project_are_switched_from_the_page() {
    let h = harness();
    let owner = login_cookie(&h).await;
    h.state.meta.create_project("Shop", None).unwrap();
    let person = || {
        h.state
            .meta
            .project_setting("shop", "ai_person_level")
            .unwrap()
    };
    let post = "/p/shop/ask/privacy";
    let to = post_form_location(&h, post, &owner, "person_level=on&back=ai").await;
    assert_eq!(to, "/settings/ai?edit=personal#line-personal");
    assert_eq!(person().as_deref(), Some("on"));
    let page = body_text(get(&h, "/settings/ai", Some(&owner), false).await).await;
    assert!(page.contains("On in 1 of "), "{page}");
    // The switch says off in words; the box of the Ask page sends nothing.
    post_form_location(&h, post, &owner, "person_level=off&back=ai").await;
    assert_ne!(person().as_deref(), Some("on"));
    // Only the page itself is a way back.
    let to = post_form_location(&h, post, &owner, "back=//evil.example").await;
    assert_eq!(to, "/p/shop/ask");
    let to = post_form_location(&h, "/p/shop/feedback/themes", &owner, "on=on&back=ai").await;
    assert_eq!(to, "/settings/ai?edit=themes#line-themes");
    assert!(openlens_engine::feedback_themes::switched(&h.state.meta, "shop").unwrap());
}
