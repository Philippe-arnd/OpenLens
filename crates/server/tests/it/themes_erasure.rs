//! A feedback theme is kept only while each of its texts can be checked
//! (D-326): someone erased leaves none behind, whatever the pass can read.

use openlens_query::{Limits, QueryEngine};

use super::voice::{capture, fake_model, put_map};
use super::*;

const NAME: &str = "Exports that never finish";

/// A server whose project has the theme [`NAME`], made of 12 people's
/// texts, and the cookie of its owner.
async fn with_a_theme() -> (Harness, String) {
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    let texts = (0..12).map(|i| {
        serde_json::json!({"event": "$feedback", "distinct_id": format!("person-{i}"),
            "properties": {"$text": format!("Export number {i} stops"), "$about": "export"}})
    });
    capture(&h, texts.collect()).await;
    let answer = format!(
        r#"{{"themes":[{{"id":"new","name":"{NAME}","texts":[0,1,2,3,4,5,6,7,8,9,10]}}]}}"#
    );
    let base = fake_model(Arc::default(), Arc::new(Mutex::new(answer))).await;
    let owner = login_cookie(&h).await;
    let form = format!("action=save&preset=ollama&base_url={base}");
    let (s, page) = post_form_body(&h, "/settings/ai", &owner, &form).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let s = post_form(&h, "/p/default/feedback/themes", &owner, "on=on").await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    openlens_server::feedback_themes_now(&h.state).await;
    assert!(stored(&h).contains(NAME), "{}", stored(&h));
    (h, owner)
}

fn stored(h: &Harness) -> String {
    let meta = &h.state.meta;
    let json = meta.project_setting("default", "feedback_themes").unwrap();
    json.unwrap_or_default()
}

async fn erase(h: &Harness, owner: &str, who: &str) {
    let uri = format!("/p/default/people/{who}/forget");
    let s = post_form(h, &uri, owner, &format!("confirm={who}")).await;
    assert_eq!(s, StatusCode::OK);
}

/// Turned off while a pass waits for the model: the other features' texts
/// stay here.
#[tokio::test]
async fn a_pass_sends_nothing_more_once_the_themes_are_off() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let h = harness();
    put_map(
        &h,
        "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n",
    )
    .await;
    let texts = (0..24).map(|i| {
        let about = if i % 2 == 0 { "export" } else { "search" };
        serde_json::json!({"event": "$feedback", "distinct_id": format!("person-{i}"),
            "properties": {"$text": format!("Number {i} stops"), "$about": about}})
    });
    capture(&h, texts.collect()).await;
    let asked = Arc::new(AtomicUsize::new(0));
    let (count, meta) = (asked.clone(), h.state.meta.clone());
    let answer = move || {
        count.fetch_add(1, Ordering::SeqCst);
        openlens_engine::feedback_themes::set(&meta, "default", false).unwrap();
        async {
            axum::Json(serde_json::json!({
                "choices": [{ "message": { "content": r#"{"themes":[]}"# } }],
            }))
        }
    };
    let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(answer));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let owner = login_cookie(&h).await;
    let form =
        format!("action=save&preset=custom&provider=openai-compatible&base_url={base}&model=m1");
    let (s, page) = post_form_body(&h, "/settings/ai", &owner, &form).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let s = post_form(&h, "/p/default/feedback/themes", &owner, "on=on").await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    openlens_server::feedback_themes_now(&h.state).await;
    assert_eq!(asked.load(Ordering::SeqCst), 1, "two features have texts");
}

/// #1227: an app with more texts than one read gives kept its themes for
/// ever, the erased person's too.
#[tokio::test]
async fn a_theme_goes_after_an_erasure_when_there_are_more_texts_than_can_be_read() {
    let (mut h, owner) = with_a_theme().await;
    let few = Limits {
        max_rows: 5,
        ..Limits::default()
    };
    h.state.query = QueryEngine::new(&h.state.data_dir, few);
    erase(&h, &owner, "person-3").await;
    openlens_server::feedback_themes_now(&h.state).await;
    assert!(!stored(&h).contains(NAME), "{}", stored(&h));
}

#[tokio::test]
async fn a_theme_goes_after_an_erasure_when_the_texts_cannot_be_read() {
    let (mut h, owner) = with_a_theme().await;
    let works = h.state.query.clone();
    h.state.query = works.failing_for_tests(&["'$feedback_recorded'"]);
    erase(&h, &owner, "person-3").await;
    openlens_server::feedback_themes_now(&h.state).await;
    assert!(!stored(&h).contains(NAME), "{}", stored(&h));
    // The next pass makes them again, without that person.
    h.state.query = works;
    openlens_server::feedback_themes_now(&h.state).await;
    assert!(stored(&h).contains(NAME), "{}", stored(&h));
}
