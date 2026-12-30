//! The blocks that left Home for the page that owns them (#1317): each page
//! shows its own, from the board that the cache keeps, and *Since your
//! visit* moves forward only when the Timeline is read.

use super::voice::capture;
use super::*;

/// The page at `uri`, once it holds `mark`: a page does not wait for a board
/// that is not counted yet.
pub(super) async fn page_with(h: &Harness, uri: &str, cookie: &str, mark: &str) -> String {
    let mut html = String::new();
    for _ in 0..600 {
        html = body_text(get(h, uri, Some(cookie), false).await).await;
        if html.contains(mark) {
            return html;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("no {mark} on {uri}: {html}");
}

/// Two days of a small app: visitors, a user, a task done.
async fn two_days(h: &Harness) {
    let map = "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n    success: export_done\n";
    h.state.meta.save_feature_map("default", map).unwrap();
    let mut events = Vec::new();
    for days in [2, 1] {
        let at = (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
        for (event, props) in [
            (
                "$pageview",
                serde_json::json!({"$pathname": "/export", "$release": "v1"}),
            ),
            ("export_done", serde_json::json!({"$release": "v1"})),
        ] {
            events.push(serde_json::json!({
                "event": event, "distinct_id": "u1", "session_id": format!("s{days}"),
                "timestamp": at, "properties": props,
            }));
        }
    }
    capture(h, events).await;
    openlens_server::flush_now(&h.state).unwrap();
}

#[tokio::test]
async fn each_page_shows_the_block_it_took_from_home() {
    let h = harness();
    two_days(&h).await;
    let owner = login_cookie(&h).await;
    for (uri, mark) in [
        ("/p/default/map", r#"id="tasks-h""#),
        ("/p/default/audience", r#"id="sess-h""#),
        ("/p/default/actions", r#"id="find-h""#),
        ("/p/default/settings/install", r#"id="seen-h""#),
    ] {
        page_with(&h, uri, &owner, mark).await;
        let home = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
        assert!(!home.contains(mark), "{mark}: {home}");
    }
    // The tab of the settings counts nothing: it has what Home counted.
    let install =
        body_text(get(&h, "/p/default/settings/install", Some(&owner), false).await).await;
    assert!(!install.contains("Not counted yet."), "{install}");
}

/// Home does not move the visit; the Timeline does when it is read. Dismissed,
/// it says nothing more.
#[tokio::test]
async fn since_your_visit_moves_when_the_timeline_is_read() {
    let h = harness();
    two_days(&h).await;
    let owner = login_cookie(&h).await;
    let user = openlens_meta::OWNER;
    let visit = || {
        let v = h.state.meta.board_visit(user, "default", "production");
        v.unwrap()
    };
    let _ = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    assert!(visit().is_none(), "Home records no visit");
    let first = body_text(get(&h, "/p/default/timeline", Some(&owner), false).await).await;
    assert!(!first.contains("Since your visit"), "a first visit");
    let mut seen = visit().unwrap();
    // Three hours ago, before the release.
    seen.seen_at -= 3 * 3600;
    seen.seen_keys = String::new();
    let meta = &h.state.meta;
    meta.set_board_visit(user, "default", "production", &seen)
        .unwrap();
    let back = body_text(get(&h, "/p/default/timeline", Some(&owner), false).await).await;
    assert!(back.contains("Since your visit"), "{back}");
    assert!(back.contains("1 release"), "{back}");
    assert!(visit().unwrap().seen_at > seen.seen_at);
    let read = post_form(&h, "/p/default/board/seen", &owner, "env=production").await;
    assert_eq!(read, StatusCode::SEE_OTHER);
    let after = body_text(get(&h, "/p/default/timeline", Some(&owner), false).await).await;
    assert!(!after.contains("Since your visit"), "{after}");
}
