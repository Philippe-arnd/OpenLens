//! The Replays page (#1390): what it opens on, and its choices.

use super::*;

fn record(h: &Harness, session: &str, who: &str) {
    let at = chrono::Utc::now() - chrono::Duration::minutes(5);
    let events = serde_json::value::RawValue::from_string("[]".into()).unwrap();
    openlens_replay::append(&h.state.data_dir, "default", session, who, 0, &events, at).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_opens_on_every_session_when_nothing_went_wrong() {
    let h = harness();
    record(&h, "rec-ann", "ann");
    record(&h, "rec-bob", "bob");
    let owner = login_cookie(&h).await;
    let page = async |query: &str| {
        let uri = format!("/p/default/replays{query}");
        let r = get(&h, &uri, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{uri}");
        body_text(r).await
    };
    let first = page("").await;
    assert!(
        first.contains("rec-ann") && first.contains("rec-bob"),
        "{first}"
    );
    assert!(first.contains("2 sessions are not read yet"));
    assert!(first.contains("Something went wrong") && !first.contains(" style="));
    // Asked for, the choice stays what it is.
    let troubled = page("?show=troubled").await;
    assert!(!troubled.contains("rec-ann"), "{troubled}");
    assert!(troubled.contains("None of these sessions has a problem"));
    // By person, by search, and in the order of before.
    let ann = page("?u=ann").await;
    assert!(ann.contains("rec-ann") && !ann.contains("rec-bob"), "{ann}");
    assert!(!page("?search=nobody").await.contains("rec-ann"));
    assert!(page("?sort=active").await.contains("rec-bob"));
    assert!(!page("?active=600").await.contains("rec-bob"));
    let r = get(&h, "/p/default/replays?show=x", Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
}
