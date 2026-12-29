//! The AI settings page: which key goes with which address, and what a save
//! says when it was not stored.

use super::*;

/// A provider that lists one model and answers; it keeps the
/// `authorization` header of every request (empty: none).
async fn provider(finish: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let key = |h: &axum::http::HeaderMap| {
        h.get("authorization")
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default()
    };
    let (listed, asked) = (seen.clone(), seen.clone());
    let app = axum::Router::new()
        .route(
            "/v1/models",
            axum::routing::get(move |h: axum::http::HeaderMap| async move {
                listed.lock().unwrap().push(key(&h));
                axum::Json(serde_json::json!({"data": [{"id": "qwen3"}]}))
            }),
        )
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |h: axum::http::HeaderMap| async move {
                asked.lock().unwrap().push(key(&h));
                axum::Json(serde_json::json!({
                    "choices": [{"finish_reason": finish, "message": {"content": "OK"}}]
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

#[tokio::test]
async fn a_key_is_used_only_at_the_address_it_was_given_for() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let (first, at_first) = provider("stop").await;
    let (second, at_second) = provider("stop").await;
    let custom = |base: &str| {
        format!("action=save&preset=custom&provider=openai-compatible&base_url={base}&model=m1")
    };

    let form = format!("{}&key=sk-first", custom(&first));
    let (s, page) = save(&h, &owner, &form).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    // Saved again without the key: the same address keeps it.
    let (s, page) = save(&h, &owner, &custom(&first)).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let (s, page) = save(&h, &owner, "action=test").await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(*at_first.lock().unwrap(), ["Bearer sk-first"]);

    // A hosted provider asks for its own key, and nothing is saved. The
    // dialog sends the stored address back with it.
    let (s, page) = save(
        &h,
        &owner,
        &format!("action=save&preset=openai&base_url={first}&model=m1"),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("Paste the OpenAI API key"), "{page}");
    assert_eq!(at_first.lock().unwrap().len(), 1, "nothing was sent");

    // Another server, by a preset then by the custom form.
    let ollama = format!("action=save&preset=ollama&base_url={second}");
    let (s, page) = save(&h, &owner, &ollama).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let form = format!("{}&key=sk-first", custom(&first));
    assert_eq!(save(&h, &owner, &form).await.0, StatusCode::OK);
    let (s, page) = save(&h, &owner, &custom(&second)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(page.contains("without the previous key"), "{page}");
    let (s, page) = save(&h, &owner, "action=test").await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let sent = at_second.lock().unwrap().clone();
    assert!(sent.len() == 2 && sent.iter().all(String::is_empty));
}

#[tokio::test]
async fn a_test_whose_answer_is_cut_does_not_say_it_works() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let (base, _) = provider("length").await;
    let form =
        format!("action=save&preset=custom&provider=openai-compatible&base_url={base}&model=m1");
    assert_eq!(save(&h, &owner, &form).await.0, StatusCode::OK);
    let (s, page) = save(&h, &owner, "action=test").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        page.contains("The test failed") && !page.contains("It works"),
        "{page}"
    );
}

/// The box of the Ask page says what the project allows now.
#[tokio::test]
async fn the_person_level_box_shows_what_is_stored() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let form = "action=save&preset=custom&provider=openai-compatible&base_url=http://127.0.0.1:9/v1&model=m1";
    assert_eq!(save(&h, &owner, form).await.0, StatusCode::OK);
    let ticked = || async {
        let page = body_text(get(&h, "/p/default/ask", Some(&owner), false).await).await;
        let at = page.find("name=\"person_level\"").unwrap();
        page[at..].split('>').next().unwrap().contains(" checked")
    };
    assert!(!ticked().await);
    for (form, on) in [("person_level=on", true), ("", false)] {
        let s = post_form(&h, "/p/default/ask/privacy", &owner, form).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert_eq!(ticked().await, on, "{form:?}");
    }
}

#[tokio::test]
async fn a_change_that_was_not_stored_is_an_error_and_not_audited() {
    let h = harness();
    // Not the owner: without the settings, nothing says when they last
    // signed out, so their session is refused (`sessions.rs`).
    let boss = serde_json::json!({
        "email": format!("boss{}example.com", '\u{40}'),
        "role": "admin",
    });
    let admin = invite(&h, boss).await;
    h.state.meta.lose_table_for_tests("settings").unwrap();
    for form in [
        "action=forget",
        "action=save&preset=off",
        "action=save&preset=custom&provider=openai-compatible&base_url=http://127.0.0.1:9/v1&model=m1&key=k",
        "action=save&preset=ollama&base_url=http://127.0.0.1:9/v1&key=k",
    ] {
        let (s, page) = save(&h, &admin, form).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{form}");
        assert!(page.contains("could not be saved now"), "{form}: {page}");
        assert!(!page.contains("no such table"), "{form}");
    }
    let s = post_form(&h, "/p/default/ask/privacy", &admin, "person_level=on").await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    let log = h.state.meta.audit_log(100).unwrap();
    assert!(
        log.iter()
            .all(|entry| !format!("{entry:?}").contains("\"ai.")),
        "{log:?}"
    );
}
