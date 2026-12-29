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
