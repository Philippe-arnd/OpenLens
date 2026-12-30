//! The Releases page (#1368): the live release against the one before, two
//! releases asked for, and the list whatever happens to the comparison.

use super::releases::{capture, conclude};
use super::*;

/// Three releases, 20, 10 and 1 days ago, four people on each.
async fn seeded() -> Harness {
    let h = harness();
    let ago = |hours: i64| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    let mut events = Vec::new();
    for i in 0..4 {
        for (rel, at) in [("v1", 24 * 20), ("v2", 24 * 10), ("v3", 30)] {
            events.push(serde_json::json!({
                "event": "$pageview", "distinct_id": format!("u{i}"),
                "session_id": format!("{rel}-s{i}"), "timestamp": ago(at),
                "properties": {"$pathname": "/", "$release": rel},
            }));
        }
    }
    capture(&h, events).await;
    openlens_server::flush_now(&h.state).unwrap();
    h
}

async fn page(h: &Harness, cookie: &str, query: &str) -> (StatusCode, String) {
    let path = format!("/p/default/releases{query}");
    let r = get(h, &path, Some(cookie), false).await;
    (r.status(), body_text(r).await)
}

/// The card of the comparison.
fn top(html: &str) -> &str {
    let from = html.find("rl-top").expect("the comparison");
    let to = html.find(r#"id="rl-list-h""#).expect("the list");
    &html[from..to]
}

#[tokio::test]
async fn the_live_release_is_compared_with_the_one_before_or_two_are_chosen() {
    let h = seeded().await;
    let owner = login_cookie(&h).await;
    let day = |days: i64| {
        let d = chrono::Utc::now() - chrono::Duration::days(days);
        d.format("%Y-%m-%d").to_string()
    };
    // One on a day of v2, one between the two releases.
    for (at, text) in [(day(10), "Prices changed"), (day(5), "Between the two")] {
        h.state
            .meta
            .add_note("default", &at, "owner", "owner", text)
            .unwrap();
    }
    let (status, html) = page(&h, &owner, "").await;
    assert_eq!(status, StatusCode::OK);
    let card = top(&html);
    assert!(card.contains("v3 against v2"), "{card}");
    assert!(card.contains("Not analysed yet"), "{card}");
    assert!(card.contains("Prices changed"), "{card}");
    assert!(!card.contains("Between the two"), "{card}");
    assert!(html.contains("v3 is live"), "{html}");

    let (status, html) = page(&h, &owner, "?env=production&release=v3&with=v1").await;
    assert_eq!(status, StatusCode::OK);
    assert!(top(&html).contains("v3 against v1"), "{html}");

    // An unknown release is refused in words, and the list stays.
    let (status, html) = page(&h, &owner, "?release=v9%3Cb%3E").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let card = top(&html);
    assert!(
        card.contains("No release v9&lt;b&gt; with traffic"),
        "{card}"
    );
    assert!(html.contains(r#"id="release-v1""#), "{html}");
}

/// What the agent concluded shows at the top and in the line, with the
/// decisions that wait on it.
#[tokio::test]
async fn a_finding_shows_at_the_top_with_the_recommendations_about_the_release() {
    let h = seeded().await;
    let owner = login_cookie(&h).await;
    conclude(&h, "v3", "regressed", "Nobody can pay.").await;
    // A conclusion alone asks for nothing; one revised with a next step does.
    let (_, html) = page(&h, &owner, "").await;
    assert!(top(&html).contains("Nobody can pay."), "{html}");
    assert!(!html.contains("recommendation about"), "{html}");
    let meta = &h.state.meta;
    let token = meta.create_api_token("write", None, "check", openlens_meta::OWNER);
    let finding = serde_json::json!({
        "id": 1, "conclusion": "regressed",
        "reason": "Nobody can pay.", "next_step": "Roll v3 back.",
    });
    let token = token.unwrap().1;
    super::agent_views::over_mcp(&h, &token, "record_finding", finding).await;
    let (_, html) = page(&h, &owner, "").await;
    let card = top(&html);
    assert!(card.contains("Nobody can pay."), "{card}");
    assert!(card.contains("1 recommendation about v3"), "{card}");
    let list = &html[html.find(r#"id="rl-list-h""#).unwrap()..];
    assert!(list.contains("Nobody can pay."), "{list}");
    assert!(!html.contains("about v2"), "{html}");
}

#[tokio::test]
async fn a_comparison_that_cannot_be_read_leaves_the_list() {
    let mut h = seeded().await;
    let owner = login_cookie(&h).await;
    h.state.query = h
        .state
        .query
        .failing_for_tests(&["SELECT g.release AS release, g.fp AS fp"]);
    let (status, html) = page(&h, &owner, "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(top(&html).contains("could not be read right now"), "{html}");
    assert!(html.contains(r#"id="release-v1""#), "{html}");
}

/// Notes that cannot be read are not days without a note.
#[tokio::test]
async fn notes_that_cannot_be_read_are_said() {
    let h = seeded().await;
    let owner = login_cookie(&h).await;
    let said = "The notes of these days could not be read now";
    let (_, html) = page(&h, &owner, "").await;
    assert!(!html.contains(said), "{html}");
    h.state.meta.lose_table_for_tests("notes").unwrap();
    let (status, html) = page(&h, &owner, "").await;
    assert_eq!(status, StatusCode::OK);
    let card = top(&html);
    assert!(
        card.contains(said) && card.contains("v3 against v2"),
        "{card}"
    );
}

/// With no release seen, the page leads to the deploy hook (#1369).
#[tokio::test]
async fn without_a_release_the_page_leads_to_the_deploy_hook() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let (status, html) = page(&h, &owner, "").await;
    assert_eq!(status, StatusCode::OK);
    let link = r#"href="/p/default/settings/install#deploy-hook""#;
    assert!(
        html.contains("No release seen yet") && html.contains(link),
        "{html}"
    );
}
