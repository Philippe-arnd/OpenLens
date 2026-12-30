//! A feature map push inside the digest's two weeks is not a change in
//! use (#1001): an added feature has no trend, a changed one is flagged,
//! and a push older than the span changes nothing.

use super::*;
use openlens_engine::inforce::MapAt;
use openlens_engine::{Delta, Digest, MapStatus, digest, digest_markdown, mark_map_changes};

const V1: &str = "features:\n  - key: search\n    name: Search\n    success: search_done\n  - key: task-details\n    name: Task details\n    success: task_saved\n    entry: { selectors: ['[data-feature=task]'] }\n";
/// v1 with `board` added and `task-details` given a second selector.
const V2: &str = "features:\n  - key: search\n    name: Search\n    success: search_done\n  - key: task-details\n    name: Task details\n    success: task_saved\n    entry: { selectors: ['[data-feature=task]', '.task-card'] }\n  - key: board\n    name: Board\n    success: board_opened\n";

fn at(version: i64, days_ago: i64, yaml: &str) -> MapAt {
    MapAt {
        version,
        saved: Utc::now() - Duration::days(days_ago),
        map: parse(yaml).map.unwrap(),
    }
}

fn delta(now: i64, before: i64) -> Delta {
    Delta { now, before }
}

fn tasks() -> Digest {
    Digest {
        tasks: vec![
            ("search".into(), delta(10, 10)),
            ("task-details".into(), delta(11, 20)),
            ("board".into(), delta(5, 0)),
        ],
        ..Digest::default()
    }
}

#[test]
fn a_push_inside_the_span_marks_added_and_changed_features_only() {
    let v2 = parse(V2).map.unwrap();
    let history = [at(1, 30, V1), at(2, 3, V2)];
    let mut d = tasks();
    mark_map_changes(&mut d, Some((&v2, 2)), &history, Utc::now());
    assert!(matches!(
        d.map_status.get("board"),
        Some(MapStatus::Added { .. })
    ));
    assert!(matches!(
        d.map_status.get("task-details"),
        Some(MapStatus::Changed { .. })
    ));
    assert!(
        !d.map_status.contains_key("search"),
        "unchanged: not listed"
    );
    let c = d.map_change.clone().unwrap();
    assert_eq!((c.from, c.to), (Some(1), 2));
}

#[test]
fn a_route_or_success_change_counts_too() {
    let base = "features:\n  - key: search\n    name: Search\n    success: search_done\n    entry: { routes: ['/search'] }\n";
    let routes = "features:\n  - key: search\n    name: Search\n    success: search_done\n    entry: { routes: ['/find'] }\n";
    let success = "features:\n  - key: search\n    name: Search\n    success: search_run\n    entry: { routes: ['/search'] }\n";
    for changed in [routes, success] {
        let m = parse(changed).map.unwrap();
        let mut d = Digest {
            tasks: vec![("search".into(), delta(3, 4))],
            ..Digest::default()
        };
        mark_map_changes(
            &mut d,
            Some((&m, 2)),
            &[at(1, 20, base), at(2, 2, changed)],
            Utc::now(),
        );
        assert!(matches!(
            d.map_status.get("search"),
            Some(MapStatus::Changed { .. })
        ));
    }
}

#[test]
fn without_a_push_in_the_span_the_digest_is_unchanged() {
    let v2 = parse(V2).map.unwrap();
    // The last push is older than the two weeks compared: both weeks were
    // counted with the same map.
    let history = [at(1, 40, V1), at(2, 20, V2)];
    let before = tasks();
    let mut after = tasks();
    mark_map_changes(&mut after, Some((&v2, 2)), &history, Utc::now());
    assert_eq!(
        digest_markdown("App", "http://x/p/p", &before),
        digest_markdown("App", "http://x/p/p", &after)
    );
    assert_eq!(
        serde_json::to_string(&before).unwrap(),
        serde_json::to_string(&after).unwrap()
    );
}

/// The issue's case: tasks counted on real events, `board` added and
/// `task-details` changed by a push 3 days ago.
#[tokio::test]
async fn the_digest_says_the_map_changed_instead_of_a_usage_change() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let day = 24 * 60;
    let ev = |user, event, mins_ago| E {
        user,
        role: "member",
        session: user,
        event,
        mins_ago,
        feature: None,
        release: "v1",
        props: "{}",
    };
    let mut rows = Vec::new();
    for (i, u) in ["u1", "u2", "u3", "u4"].into_iter().enumerate() {
        let i = i as i64;
        rows.push(ev(u, "search_done", day + i));
        rows.push(ev(u, "search_done", 9 * day + i));
        rows.push(ev(u, "task_saved", 9 * day + i));
        rows.push(ev(u, "task_saved", 10 * day + i));
    }
    rows.push(ev("u1", "task_saved", day));
    rows.push(ev("u1", "board_opened", day));
    rows.push(ev("u2", "board_opened", 2 * day));
    let evs: Vec<_> = rows.iter().enumerate().map(|(i, e)| mk(e, i)).collect();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());

    let v2 = parse(V2).map.unwrap();
    // As in the issue: v2 saved 10 days ago (no feature change), v3 3
    // days ago adds `board` and changes `task-details`; v1 is older than
    // the two weeks, so it is the map in force when they began.
    let history = [at(1, 30, V1), at(2, 10, V1), at(3, 3, V2)];
    let mut d = digest(&q, "p", Some((&v2, 3)), &openlens_engine::Week::default())
        .await
        .unwrap();
    let plain = digest_markdown("App", "http://x/p/p", &d);
    assert!(
        plain.contains("new this week"),
        "the misleading line: {plain}"
    );
    mark_map_changes(&mut d, Some((&v2, 3)), &history, Utc::now());
    let md = digest_markdown("App", "http://x/p/p", &d);

    let on = history[2].saved.format("%Y-%m-%d").to_string();
    assert!(
        md.contains(&format!(
            "Feature map updated on {on} (v1 → v3): trends of the changed features are not comparable"
        )),
        "{md}"
    );
    let line = |key: &str| {
        md.lines()
            .find(|l| l.starts_with(&format!("- **{key}:**")))
            .unwrap()
            .to_owned()
    };
    assert!(line("board").contains("new in the map"), "{md}");
    assert!(
        !line("board").contains('%'),
        "no trend for an added feature"
    );
    assert!(
        line("task-details").contains(&format!("map changed on {on}")),
        "{md}"
    );
    assert!(
        line("task-details").contains('%'),
        "the trend stays, flagged"
    );
    assert!(!line("search").contains("map"), "unchanged feature: {md}");
    assert!(!md.contains("new this week"), "{md}");

    let json = serde_json::to_value(&d).unwrap();
    assert_eq!(json["map_change"]["from"], 1);
    assert_eq!(json["map_change"]["to"], 3);
    assert_eq!(json["map_status"]["board"]["status"], "added");
    assert_eq!(json["map_status"]["task-details"]["status"], "changed");
}
