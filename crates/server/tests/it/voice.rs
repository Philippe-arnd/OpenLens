//! What users say (#718): feedback per feature, texts for admins and the
//! automation token only, grouped by the feature they name, their page's
//! or the users' words (#1126); what agents recorded, second-hand
//! (#1130); the themes the model groups them into, for admins (#1127),
//! and how each theme's people behave against the others (#1128).
//! Account health (#719): an account whose active users drop shows by how much,
//! small accounts are grouped.

use super::*;

pub(super) async fn put_map(h: &Harness, yaml: &'static str) {
    let r = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/feature-map")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(yaml))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
}

pub(super) async fn capture(h: &Harness, events: Vec<serde_json::Value>) {
    let (status, _) = post(
        h,
        "/capture",
        serde_json::json!({ "key": h.key, "batch": events })
            .to_string()
            .into_bytes(),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

/// The JSON the automation token reads at `uri`.
async fn read(h: &Harness, uri: &str) -> serde_json::Value {
    serde_json::from_str(&body_text(get(h, uri, None, true).await).await).unwrap()
}

#[tokio::test]
async fn viewers_get_feedback_counts_without_the_texts() {
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    let said = "The export button hides under the fold";
    let earlier = (chrono::Utc::now() - chrono::Duration::minutes(5)).to_rfc3339();
    capture(
        &h,
        vec![
            serde_json::json!({"event": "$feedback", "distinct_id": "u1", "properties": {"$text": said, "$about": "export", "$rating": 2}}),
            serde_json::json!({"event": "$feedback", "distinct_id": "u2", "timestamp": earlier, "properties": {"text": "Love it", "feature": "export", "rating": 5}}),
            serde_json::json!({"event": "$feedback", "distinct_id": "u3", "properties": {"$text": "Elsewhere"}}),
        ],
    )
    .await;

    // The automation token reads the texts.
    let api: serde_json::Value = serde_json::from_str(
        &body_text(
            get(
                &h,
                "/api/projects/default/feedback?feature=export",
                None,
                true,
            )
            .await,
        )
        .await,
    )
    .unwrap();
    assert_eq!(api["texts"], true, "{api}");
    assert_eq!(api["total"], 2, "{api}");
    let texts: Vec<&str> = api["latest"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["text"].as_str())
        .collect();
    assert!(texts.contains(&said) && texts.contains(&"Love it"), "{api}");
    assert!(!texts.contains(&"Elsewhere"), "{api}");

    // An admin's feature page shows the latest; a viewer's the rating and the
    // count only.
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/features/export", Some(&owner), false).await).await;
    assert!(page.contains("3.5 of 5") && page.contains(said), "{page}");
    let viewer = invite(
        &h,
        serde_json::json!({"email": "viewer@example.com", "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let page = body_text(get(&h, "/p/default/features/export", Some(&viewer), false).await).await;
    assert!(
        page.contains("3.5 of 5") && page.contains("from 2 ratings"),
        "{page}"
    );
    assert!(!page.contains(said) && !page.contains("Love it"), "{page}");
    assert!(page.contains("Only admins read what users wrote"), "{page}");
}

#[tokio::test]
async fn feedback_is_grouped_by_the_feature_it_names_its_page_or_the_users_words() {
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: editor\n    name: Editor\n    renamed_from: [writer]\n    says: [\"journal\"]\n    entry: { routes: ['/editor'] }\n  - key: settings\n    name: Settings\n    entry: { routes: ['/settings'] }\n",
    )
    .await;
    let mood = "Cannot find the language switch";
    capture(
        &h,
        vec![
            serde_json::json!({"event": "$feedback", "distinct_id": "u1", "properties": {"$text": "Named by its old key", "$about": "writer", "$rating": 2, "$pathname": "/settings"}}),
            serde_json::json!({"event": "$feedback", "distinct_id": "u2", "properties": {"$text": "Sent from its page", "$rating": 4, "$pathname": "/editor"}}),
            serde_json::json!({"event": "$feedback", "distinct_id": "u3", "properties": {"$text": "My journal loses lines", "$pathname": "/"}}),
            serde_json::json!({"event": "$mood", "distinct_id": "u4", "properties": {"$level": 1, "$text": mood, "$pathname": "/settings"}}),
            serde_json::json!({"event": "$mood", "distinct_id": "u5", "properties": {"$level": 3, "$text": "Lovely", "$pathname": "/settings"}}),
            serde_json::json!({"event": "$feedback", "distinct_id": "u6", "properties": {"$text": "Nothing to place"}}),
        ],
    )
    .await;
    let all = read(&h, "/api/projects/default/feedback").await;
    assert_eq!(
        (all["total"].as_i64(), all["not_great"].as_i64()),
        (Some(4), Some(1)),
        "{all}"
    );
    // The most first, the texts without a feature last.
    let groups = all["groups"].as_array().unwrap();
    let keys: Vec<Option<&str>> = groups.iter().map(|g| g["feature"].as_str()).collect();
    assert_eq!(keys, vec![Some("editor"), Some("settings"), None], "{all}");
    assert_eq!(groups[0]["total"], 3, "{all}");
    assert_eq!(
        (groups[1]["total"].as_i64(), groups[1]["not_great"].as_i64()),
        (Some(0), Some(1)),
        "{all}"
    );
    let placed = |said: &str| {
        all["latest"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["text"] == said)
            .map(|i| {
                (
                    i["feature"].clone(),
                    i["found"].clone(),
                    i["source"].clone(),
                )
            })
    };
    let at = |k: &str, how: &str, from: &str| {
        Some((
            serde_json::json!(k),
            serde_json::json!(how),
            serde_json::json!(from),
        ))
    };
    assert_eq!(
        placed("Named by its old key"),
        at("editor", "named", "feedback"),
        "{all}"
    );
    assert_eq!(
        placed("Sent from its page"),
        at("editor", "page", "feedback"),
        "{all}"
    );
    assert_eq!(
        placed("My journal loses lines"),
        at("editor", "words", "feedback"),
        "{all}"
    );
    assert_eq!(placed(mood), at("settings", "page", "mood_check"), "{all}");
    // Only the texts after Not great.
    assert_eq!(placed("Lovely"), None, "{all}");

    // One feature, by its old key too.
    // Two texts at a time, each once; a theme is one of a feature (#1400).
    let list = "/api/projects/default/feedback";
    let first = read(&h, &format!("{list}?limit=2")).await;
    let next = first["next"].as_str().unwrap();
    let rest = read(&h, &format!("{list}?cursor={next}")).await;
    let seen = [&first, &rest].map(|r| r["latest"].as_array().unwrap().len());
    assert_eq!(seen[0] + seen[1], all["latest"].as_array().unwrap().len());
    assert!(rest["next"].is_null() && rest["total"] == all["total"]);
    assert!(all["release"].is_null(), "no release came: {all}");
    for wrong in ["theme=t1", "theme=t1&feature=editor", "cursor=x"] {
        let answer = get(&h, &format!("{list}?{wrong}"), None, true).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{wrong}");
    }
    let editor = read(&h, "/api/projects/default/feedback?feature=writer").await;
    assert_eq!(
        (editor["total"].as_i64(), editor["not_great"].as_i64()),
        (Some(3), Some(0)),
        "{editor}"
    );
    let settings = read(&h, "/api/projects/default/feedback?feature=settings").await;
    assert_eq!(
        (settings["total"].as_i64(), settings["not_great"].as_i64()),
        (Some(0), Some(1)),
        "{settings}"
    );

    // The page: texts for an admin, counts for a viewer.
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/feedback", Some(&owner), false).await).await;
    assert!(
        page.contains("Named by its old key") && page.contains(mood),
        "{page}"
    );
    assert!(
        page.contains("No feature found") && page.contains("Not great: 1"),
        "{page}"
    );
    let feature =
        body_text(get(&h, "/p/default/features/settings", Some(&owner), false).await).await;
    // On a feature's page: the latest text, and a link to all of them.
    assert!(
        feature.contains(mood) && feature.contains("1 text."),
        "{feature}"
    );
    let all = "/p/default/feedback?feature=settings&env=production";
    let link = format!("href=\"{}\"", all.replace('&', "&amp;"));
    assert!(feature.contains(&link), "{feature}");
    let its = body_text(get(&h, all, Some(&owner), false).await).await;
    assert!(
        its.contains(mood) && !its.contains("Named by its old key"),
        "{its}"
    );
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("reader{}example.org", '@'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let page = body_text(get(&h, "/p/default/feedback", Some(&viewer), false).await).await;
    assert!(
        page.contains("Only admins read what users wrote.") && page.contains("Not great: 1"),
        "{page}"
    );
    assert!(
        !page.contains(mood) && !page.contains("Named by its old key"),
        "{page}"
    );
}

/// `POST /api/projects/default/feedback` with the admin token: its status
/// and answer.
async fn record(h: &Harness, body: serde_json::Value) -> (StatusCode, serde_json::Value) {
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/api/projects/default/feedback")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = r.status();
    let text = body_text(r).await;
    (status, serde_json::from_str(&text).unwrap_or_default())
}

/// #1130: what someone heard, recorded by the agent, is listed with its
/// source, never counts as activity and goes with the person.
#[tokio::test]
async fn an_agent_records_what_someone_heard_and_it_never_counts_as_activity() {
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    renamed_from: [exports]\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    let heard = "The export times out on big reports";
    let (status, r) = record(
        &h,
        serde_json::json!({"text": heard, "source": "email", "feature": "exports", "rating": 1, "distinct_id": "ana"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(
        (r["feature"].as_str(), r["source"].as_str()),
        (Some("export"), Some("email")),
        "{r}"
    );
    let (status, r) = record(
        &h,
        serde_json::json!({"text": "Support asked for a CSV export", "source": "support"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    for bad in [
        serde_json::json!({"text": "x", "source": "email", "feature": "nope"}),
        serde_json::json!({"text": "x", "source": "chat"}),
        serde_json::json!({"text": "  ", "source": "email"}),
    ] {
        assert_eq!(
            record(&h, bad.clone()).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}"
        );
    }
    // The public key cannot forge one.
    capture(
        &h,
        vec![serde_json::json!({"event": "$feedback_recorded", "distinct_id": "eve", "properties": {"$text": "Forged", "$source": "email"}})],
    )
    .await;

    let all = read(&h, "/api/projects/default/feedback").await;
    assert_eq!(
        (all["total"].as_i64(), all["recorded"].as_i64()),
        (Some(0), Some(2)),
        "{all}"
    );
    // Second-hand: its rating is in no mean.
    assert!(all["mean_rating"].is_null(), "{all}");
    assert!(!all.to_string().contains("Forged"), "{all}");
    let item = |said: &str| {
        all["latest"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["text"] == said)
            .cloned()
            .unwrap_or_default()
    };
    let email = item(heard);
    assert_eq!(
        (
            email["source"].as_str(),
            email["feature"].as_str(),
            email["found"].as_str(),
            email["rating"].as_i64(),
            email["distinct_id"].as_str()
        ),
        (
            Some("email"),
            Some("export"),
            Some("named"),
            Some(1),
            Some("ana")
        ),
        "{all}"
    );
    let support = item("Support asked for a CSV export");
    assert_eq!(
        (support["source"].as_str(), support["distinct_id"].as_str()),
        (Some("support"), Some("")),
        "{all}"
    );
    // The Feedback page says where an admin's texts were heard.
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/feedback", Some(&owner), false).await).await;
    assert!(
        page.contains(heard) && page.contains("(from an email)"),
        "{page}"
    );

    // Not activity: the events view never holds it.
    let n = |sql: &'static str| {
        let q = h.state.query.clone();
        async move {
            q.sql("default", sql).await.unwrap().rows[0]["n"]
                .as_i64()
                .unwrap()
        }
    };
    assert_eq!(
        n("SELECT count(*) AS n FROM events WHERE distinct_id = 'ana'").await,
        0
    );
    assert_eq!(
        n("SELECT count(*) AS n FROM raw_events WHERE distinct_id = 'ana'").await,
        1
    );

    // Erasing the person takes it, and nothing more is recorded for them.
    assert_eq!(
        post_form(&h, "/p/default/people/ana/forget", &owner, "confirm=ana").await,
        StatusCode::OK
    );
    let after = read(&h, "/api/projects/default/feedback").await;
    assert_eq!(after["recorded"].as_i64(), Some(1), "{after}");
    assert!(!after.to_string().contains(heard), "{after}");
    let (status, r) = record(
        &h,
        serde_json::json!({"text": "Again", "source": "conversation", "distinct_id": "ana"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
}

#[tokio::test]
async fn an_account_whose_users_drop_says_by_how_much_and_small_ones_are_grouped() {
    let h = harness();
    // Nothing new while the app sends no account.
    capture(
        &h,
        vec![serde_json::json!({"event": "$pageview", "distinct_id": "solo", "properties": {"$pathname": "/"}})],
    )
    .await;
    let none: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/accounts", None, true).await).await,
    )
    .unwrap();
    assert!(none["accounts"].as_array().unwrap().is_empty(), "{none}");
    assert_eq!(none["small"]["accounts"], 0, "{none}");
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/accounts", Some(&owner), false).await).await;
    assert!(
        !page.contains(r#"id="acc-h""#) && page.contains("identify("),
        "{page}"
    );
    // No account: Audience does not lead to them.
    let audience = body_text(get(&h, "/p/default/audience", Some(&owner), false).await).await;
    assert!(!audience.contains("/p/default/accounts?"), "{audience}");

    let ts = |d: i64| (chrono::Utc::now() - chrono::Duration::days(d)).to_rfc3339();
    let mut events = Vec::new();
    // Acme: four users active 40 days ago, two of them still active.
    for (i, still) in [(0, true), (1, true), (2, false), (3, false)] {
        let u = format!("acme{i}");
        let props = serde_json::json!({"$account": "acme", "$plan": "pro", "$pathname": "/"});
        events.push(serde_json::json!({"event": "$identify", "distinct_id": u, "timestamp": ts(40), "properties": props.clone()}));
        events.push(serde_json::json!({"event": "$pageview", "distinct_id": u, "timestamp": ts(40), "properties": props.clone()}));
        if still {
            events.push(serde_json::json!({"event": "$pageview", "distinct_id": u, "timestamp": ts(2), "properties": props.clone()}));
        }
    }
    // Duo: two users, both active.
    for i in 0..2 {
        let u = format!("duo{i}");
        let props = serde_json::json!({"$account": "duo", "$pathname": "/"});
        events.push(serde_json::json!({"event": "$identify", "distinct_id": u, "timestamp": ts(3), "properties": props.clone()}));
        events.push(serde_json::json!({"event": "$pageview", "distinct_id": u, "timestamp": ts(3), "properties": props.clone()}));
    }
    capture(&h, events).await;

    let v: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/accounts", None, true).await).await,
    )
    .unwrap();
    let list = v["accounts"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{v}");
    let acme = &list[0];
    assert_eq!(acme["account"], "acme", "{v}");
    assert!(acme.get("state").is_none(), "{v}");
    assert_eq!(acme["change"], -0.5, "{v}");
    assert_eq!(v["listed"], 1, "{v}");
    assert!(
        acme["active_share"].as_f64().unwrap() < acme["previous_share"].as_f64().unwrap(),
        "{v}"
    );
    // #1097: the share with its range, wide for four people.
    let range = &acme["active_share_range"];
    assert!(
        range["high"].as_f64().unwrap() - range["low"].as_f64().unwrap() > 0.5,
        "{v}"
    );
    assert_eq!(acme["plan"], "pro", "{v}");
    assert_eq!(v["small"]["accounts"], 1, "{v}");
    assert!(!v.to_string().contains("duo"), "{v}");
    let page = body_text(get(&h, "/p/default/accounts", Some(&owner), false).await).await;
    let section = &page[page.find(r#"id="acc-h""#).unwrap()..];
    assert!(
        section.contains("acme") && section.contains("−50 pts") && !section.contains("at risk"),
        "{section}"
    );
    assert!(!section.contains("duo"), "{section}");
    assert!(section.contains("1 small account"), "{section}");
    // Audience leads to them, and an old link to the list too.
    let r = get(&h, "/p/default/audience", Some(&owner), false).await;
    assert!(body_text(r).await.contains("/p/default/accounts?"));
    let old = "/p/default/audience?accounts_sort=change";
    let r = get(&h, old, Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(r.headers()["location"], "/p/default/accounts?sort=change");

    // The caller filters and sorts; small accounts stay unnamed whatever
    // the filters.
    let list = |query: &'static str| {
        let h = &h;
        async move {
            let r = get(
                h,
                &format!("/api/projects/default/accounts?{query}"),
                None,
                true,
            )
            .await;
            (r.status(), body_text(r).await)
        }
    };
    let (status, text) = list("sort=change&min_drop=50").await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert!(text.contains("acme") && !text.contains("duo"), "{text}");
    let (_, text) = list("sort=last_active&min_drop=0&idle_days=0").await;
    assert!(!text.contains("duo"), "{text}");
    let (_, text) = list("min_drop=51").await;
    assert!(!text.contains("acme"), "{text}");
    for bad in ["sort=at_risk", "min_drop=101", "idle_days=-1"] {
        assert_eq!(list(bad).await.0, StatusCode::BAD_REQUEST, "{bad}");
    }
}

/// A fake OpenAI-compatible model (#1127): it lists one model, keeps
/// every body it is sent and answers what `reply` holds.
pub(super) async fn fake_model(seen: Arc<Mutex<Vec<String>>>, reply: Arc<Mutex<String>>) -> String {
    let app = axum::Router::new()
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |body: String| {
                let (seen, reply) = (seen.clone(), reply.clone());
                async move {
                    seen.lock().unwrap().push(body);
                    let content = reply.lock().unwrap().clone();
                    axum::Json(serde_json::json!({
                        "choices": [{"message": {"content": content}}],
                        "usage": {"prompt_tokens": 100, "completion_tokens": 10}
                    }))
                }
            }),
        )
        .route(
            "/v1/models",
            axum::routing::get(|| async {
                axum::Json(serde_json::json!({"data": [{"id": "qwen3"}]}))
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}/v1")
}

/// #1127: while an admin has them on and a model is set, the model groups
/// each feature's texts into themes, once a day. Its answer is taken
/// whole or refused, only the texts are sent, only admins see the themes,
/// and off removes them.
#[tokio::test]
async fn the_model_groups_a_features_texts_into_themes_for_admins_only() {
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    capture(
        &h,
        (0..12)
            .map(|i| {
                serde_json::json!({"event": "$feedback", "distinct_id": format!("person-{i}"),
                    "properties": {"$text": format!("Export number {i} never finishes"), "$about": "export", "$rating": 2}})
            })
            .collect(),
    )
    .await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let hostile = r#"{"themes":[{"id":"new","name":"See https://evil.example","texts":[0,1]}]}"#;
    let reply = Arc::new(Mutex::new(hostile.to_owned()));
    let base = fake_model(seen.clone(), reply.clone()).await;
    let owner = login_cookie(&h).await;
    let (s, page) = post_form_body(
        &h,
        "/settings/ai",
        &owner,
        &format!("action=save&preset=ollama&base_url={base}"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let grouped = |seen: &Arc<Mutex<Vec<String>>>| -> Vec<String> {
        let all = seen.lock().unwrap();
        all.iter()
            .filter(|b| b.contains("<texts>"))
            .cloned()
            .collect()
    };
    let page_of = |cookie: String| {
        let h = &h;
        async move { body_text(get(h, "/p/default/feedback", Some(&cookie), false).await).await }
    };

    // Off by default: nothing is sent.
    openlens_server::feedback_themes_now(&h.state).await;
    assert!(grouped(&seen).is_empty());
    assert!(page_of(owner.clone()).await.contains("Turn on"));

    // A token cannot turn them on; an admin signed in can.
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/p/default/feedback/themes")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("on=on"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    assert!(page_of(owner.clone()).await.contains("Turn on"));
    let switch = |body: &'static str| post_form(&h, "/p/default/feedback/themes", &owner, body);
    assert_eq!(switch("on=on").await, StatusCode::SEE_OTHER);

    // A hostile answer is refused whole, and the admins are told.
    openlens_server::feedback_themes_now(&h.state).await;
    let bodies = grouped(&seen);
    assert_eq!(bodies.len(), 1, "one feature, one request");
    assert!(bodies[0].contains("Export number 11 never finishes"));
    assert!(!bodies[0].contains("person-"), "never who wrote them");
    let page = page_of(owner.clone()).await;
    assert!(
        page.contains("answer was refused") && !page.contains("evil.example"),
        "{page}"
    );
    // Once a day: a second pass sends nothing.
    openlens_server::feedback_themes_now(&h.state).await;
    assert_eq!(grouped(&seen).len(), 1);

    // Off then on starts afresh, and a sound answer makes a theme.
    assert_eq!(switch("").await, StatusCode::SEE_OTHER);
    assert_eq!(switch("on=on").await, StatusCode::SEE_OTHER);
    let all: Vec<String> = (0..12).map(|i| i.to_string()).collect();
    *reply.lock().unwrap() = format!(
        r#"{{"themes":[{{"id":"new","name":"Exports that never finish","texts":[{}]}}]}}"#,
        all.join(",")
    );
    openlens_server::feedback_themes_now(&h.state).await;
    assert_eq!(grouped(&seen).len(), 2);
    let page = page_of(owner.clone()).await;
    assert!(
        page.contains("Exports that never finish") && page.contains("Last pass:"),
        "{page}"
    );
    let api = read(&h, "/api/projects/default/feedback").await;
    let theme = &api["groups"][0]["themes"][0];
    assert_eq!(theme["name"], "Exports that never finish", "{api}");
    assert_eq!(theme["count"], 12, "{api}");
    let sent = body_text(get(&h, "/p/default/feedback/sent", Some(&owner), false).await).await;
    assert!(sent.contains("Export number 0 never finishes"), "{sent}");

    // A viewer sees neither the themes nor the switch, nor what was sent.
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("viewer{}example.org", '@'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let page = page_of(viewer.clone()).await;
    assert!(page.contains("Only admins read what users wrote"), "{page}");
    assert!(
        !page.contains("Exports that never finish") && !page.contains("Turn off"),
        "{page}"
    );
    let r = get(&h, "/p/default/feedback/sent", Some(&viewer), false).await;
    assert_eq!(r.status(), StatusCode::FORBIDDEN);

    // Off removes the themes and what was sent; the counts stay.
    assert_eq!(switch("").await, StatusCode::SEE_OTHER);
    let api = read(&h, "/api/projects/default/feedback").await;
    assert!(api["groups"][0].get("themes").is_none(), "{api}");
    assert_eq!(api["total"], 12, "{api}");
    let sent = body_text(get(&h, "/p/default/feedback/sent", Some(&owner), false).await).await;
    assert!(!sent.contains("Export number"), "{sent}");
}

/// A person erased while the model answers: what was sent is not kept, and
/// the next pass groups the day's texts again, without theirs.
#[tokio::test]
async fn a_person_erased_during_a_themes_pass_does_not_stay_in_it() {
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    capture(
        &h,
        (0..12)
            .map(|i| {
                serde_json::json!({"event": "$feedback", "distinct_id": format!("person-{i}"),
                    "properties": {"$text": format!("Export number {i} never finishes"), "$about": "export"}})
            })
            .collect(),
    )
    .await;
    // A model that answers once told to.
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let asked = Arc::new(tokio::sync::Notify::new());
    let answer = Arc::new(tokio::sync::Notify::new());
    let (s, a, b) = (seen.clone(), asked.clone(), answer.clone());
    let app = axum::Router::new()
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |body: String| {
                let (seen, asked, answer) = (s.clone(), a.clone(), b.clone());
                async move {
                    if body.contains("Export number") {
                        seen.lock().unwrap().push(body);
                        asked.notify_one();
                        answer.notified().await;
                    }
                    axum::Json(serde_json::json!({
                        "choices": [{"message": {"content":
                            r#"{"themes":[{"id":"new","name":"Exports that never finish","texts":[0,1,2,3,4,5,6,7,8,9,10]}]}"#}}],
                        "usage": {"prompt_tokens": 100, "completion_tokens": 10}
                    }))
                }
            }),
        )
        .route(
            "/v1/models",
            axum::routing::get(|| async {
                axum::Json(serde_json::json!({"data": [{"id": "qwen3"}]}))
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let owner = login_cookie(&h).await;
    let (s, page) = post_form_body(
        &h,
        "/settings/ai",
        &owner,
        &format!("action=save&preset=ollama&base_url={base}"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(
        post_form(&h, "/p/default/feedback/themes", &owner, "on=on").await,
        StatusCode::SEE_OTHER
    );

    let erase = async {
        asked.notified().await;
        let s = post_form(
            &h,
            "/p/default/people/person-3/forget",
            &owner,
            "confirm=person-3",
        )
        .await;
        answer.notify_one();
        s
    };
    let ((), s) = tokio::join!(openlens_server::feedback_themes_now(&h.state), erase);
    assert_eq!(s, StatusCode::OK);
    let sent = body_text(get(&h, "/p/default/feedback/sent", Some(&owner), false).await).await;
    assert!(!sent.contains("Export number"), "{sent}");

    answer.notify_one();
    openlens_server::feedback_themes_now(&h.state).await;
    let bodies = seen.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2, "the texts are grouped again today");
    assert!(bodies[0].contains("Export number 3 "), "{}", bodies[0]);
    assert!(!bodies[1].contains("Export number 3 "), "{}", bodies[1]);
    assert!(bodies[1].contains("Export number 4 "), "{}", bodies[1]);
}

/// Without a model any more, an erasure still takes the theme's name away.
#[tokio::test]
async fn a_theme_goes_with_an_erased_text_even_without_a_model() {
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    capture(
        &h,
        (0..12)
            .map(|i| {
                serde_json::json!({"event": "$feedback", "distinct_id": format!("person-{i}"),
                    "properties": {"$text": format!("Export number {i} never finishes"), "$about": "export"}})
            })
            .collect(),
    )
    .await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let answer = r#"{"themes":[{"id":"new","name":"Exports that never finish","texts":[0,1,2,3,4,5,6,7,8,9,10,11]}]}"#;
    let base = fake_model(seen.clone(), Arc::new(Mutex::new(answer.to_owned()))).await;
    let owner = login_cookie(&h).await;
    let form = format!("action=save&preset=ollama&base_url={base}");
    let (s, page) = post_form_body(&h, "/settings/ai", &owner, &form).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(
        post_form(&h, "/p/default/feedback/themes", &owner, "on=on").await,
        StatusCode::SEE_OTHER
    );
    openlens_server::feedback_themes_now(&h.state).await;
    let stored = |h: &Harness| {
        h.state
            .meta
            .project_setting("default", "feedback_themes")
            .unwrap()
            .unwrap_or_default()
    };
    assert!(stored(&h).contains("Exports that never finish"));

    h.state.meta.set_setting("ai_provider", "").unwrap();
    let asked = seen.lock().unwrap().len();
    let s = post_form(
        &h,
        "/p/default/people/person-3/forget",
        &owner,
        "confirm=person-3",
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::feedback_themes_now(&h.state).await;
    assert!(!stored(&h).contains("Exports that never finish"));
    assert_eq!(seen.lock().unwrap().len(), asked, "nothing was sent");
}

/// A fake model that groups by a word (#1128): the texts with "Dark" in
/// one theme, the others in another. It reads the user's message only:
/// the system prompt names `<texts>` too.
async fn sorting_model() -> String {
    let app = axum::Router::new()
        .route(
            "/v1/chat/completions",
            axum::routing::post(|body: String| async move {
                let v: serde_json::Value = serde_json::from_str(&body).unwrap();
                let data = v["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|m| m["role"] == "user")
                    .filter_map(|m| m["content"].as_str())
                    .find(|c| c.contains("<texts>"))
                    .unwrap_or("")
                    .to_owned();
                let (mut export, mut dark) = (Vec::new(), Vec::new());
                for line in data.lines() {
                    if let Some((n, said)) = line.split_once(": ")
                        && let Ok(i) = n.parse::<usize>()
                    {
                        if said.contains("Dark") {
                            dark.push(i)
                        } else {
                            export.push(i)
                        }
                    }
                }
                let answer = serde_json::json!({"themes": [
                    {"id": "new", "name": "Exports that never finish", "texts": export},
                    {"id": "new", "name": "Wants a dark theme", "texts": dark}
                ]});
                axum::Json(serde_json::json!({
                    "choices": [{"message": {"content": answer.to_string()}}],
                    "usage": {"prompt_tokens": 100, "completion_tokens": 10}
                }))
            }),
        )
        .route(
            "/v1/models",
            axum::routing::get(|| async {
                axum::Json(serde_json::json!({"data": [{"id": "qwen3"}]}))
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}/v1")
}

/// #1128: the people of a theme who fail a feature more often than its
/// other users are said to, with both rates, both group sizes and the
/// difference with its interval; a theme of fewer than 3 people is not
/// compared, and says why.
#[tokio::test]
async fn a_themes_people_are_compared_with_the_features_other_users() {
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    success: export_done\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    let page = |who: String| serde_json::json!({"event": "$pageview", "distinct_id": who, "properties": {"$pathname": "/export"}});
    let mut events = Vec::new();
    // 12 people write that exports never finish, and never complete one.
    for i in 0..12 {
        events.push(page(format!("stuck-{i}")));
        events.push(
            serde_json::json!({"event": "$feedback", "distinct_id": format!("stuck-{i}"),
            "properties": {"$text": format!("Export {i} never finishes"), "$about": "export"}}),
        );
    }
    // 2 people want a dark theme.
    for i in 0..2 {
        events.push(page(format!("night-{i}")));
        events.push(
            serde_json::json!({"event": "$feedback", "distinct_id": format!("night-{i}"),
            "properties": {"$text": format!("Dark mode {i} please"), "$about": "export"}}),
        );
    }
    // 20 other users complete their export.
    for i in 0..20 {
        events.push(page(format!("fine-{i}")));
        events.push(
            serde_json::json!({"event": "export_done", "distinct_id": format!("fine-{i}"),
            "properties": {"$pathname": "/export"}}),
        );
    }
    capture(&h, events).await;
    let base = sorting_model().await;
    let owner = login_cookie(&h).await;
    let (s, body) = post_form_body(
        &h,
        "/settings/ai",
        &owner,
        &format!("action=save&preset=ollama&base_url={base}"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(
        post_form(&h, "/p/default/feedback/themes", &owner, "on=on").await,
        StatusCode::SEE_OTHER
    );
    openlens_server::feedback_themes_now(&h.state).await;

    let api = read(&h, "/api/projects/default/feedback").await;
    let themes = api["groups"][0]["themes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let named = |name: &str| {
        themes
            .iter()
            .find(|t| t["name"] == name)
            .cloned()
            .unwrap_or_default()
    };
    let stuck = named("Exports that never finish");
    let b = &stuck["behaviour"];
    assert!(b.is_object(), "{api}");
    assert_eq!(
        (
            b["people"].as_i64(),
            b["users"].as_i64(),
            b["others"].as_i64()
        ),
        (Some(12), Some(12), Some(22)),
        "{b}"
    );
    let done = b["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["measure"] == "succeeded")
        .cloned()
        .unwrap_or_default();
    assert_eq!(done["theme"], serde_json::json!([0, 12]), "{b}");
    assert_eq!(done["others"], serde_json::json!([20, 22]), "{b}");
    assert!(done["interval"][1].as_f64().unwrap() < 0.0, "{b}");
    assert!(done["p"].as_f64().unwrap() < 0.01, "{b}");
    assert!(
        api["behaviour_tests"]["compared"].as_u64() >= Some(3),
        "{api}"
    );
    // Two people: no comparison, and why.
    let night = named("Wants a dark theme");
    assert!(
        night["behaviour"]["measures"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{night}"
    );
    assert!(
        night["behaviour"]["why"]
            .as_str()
            .unwrap_or("")
            .contains("Fewer than 3 people"),
        "{night}"
    );
    // The page says it too, for admins only.
    let page = body_text(get(&h, "/p/default/feedback", Some(&owner), false).await).await;
    assert!(
        page.contains("Completed the task: 0% against 91%")
            && page.contains("points, 95% interval"),
        "{page}"
    );
}
