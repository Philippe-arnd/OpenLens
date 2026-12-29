//! How long the tasks of one feature take, for its page (#1198), read five
//! days at a time (D-267).

use super::*;
use openlens_engine::{TaskTime, feature_task_time};
use openlens_query::QueryError;

/// `event` by `ann`, `mins_ago`; the use of `export` when it is a click.
fn ev(event: &str, mins_ago: i64) -> E<'_> {
    E {
        user: "ann",
        role: "member",
        session: "s",
        event,
        mins_ago,
        feature: (event == "$click").then_some("export"),
        release: "v1",
        props: "{}",
    }
}

/// How long exporting takes in `events`, for an engine with these `limits`.
async fn exporting(events: &[Event], limits: Limits) -> (tempfile::TempDir, QueryEngine, TaskTime) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), limits);
    let map = parse("features:\n  - key: export\n    name: Export\n    success: export_done\n")
        .map
        .unwrap();
    let time = feature_task_time(&q, "p", &map, &Filters::default(), "export")
        .await
        .unwrap()
        .unwrap();
    (dir, q, time)
}

/// Exporting takes a few minutes. Saving is over where it starts: the
/// event of its first use and its success event have the same time (#612).
#[tokio::test]
async fn a_feature_page_times_its_tasks_unless_they_take_no_time() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let ev = |event, mins_ago, feature| E {
        user: "ann",
        role: "member",
        session: "s",
        event,
        mins_ago,
        feature,
        release: "v1",
        props: "{}",
    };
    let mut evs: Vec<Event> = [
        ev("$click", 20, Some("export")),
        ev("export_done", 15, None),
        ev("$click", 5, Some("save")),
        ev("saved", 5, None),
    ]
    .iter()
    .enumerate()
    .map(|(n, e)| mk(e, n))
    .collect();
    evs[3].timestamp = evs[2].timestamp;
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let map = parse(
        "features:\n  - key: export\n    name: Export\n    success: export_done\n\
         \x20 - key: save\n    name: Save\n    success: saved\n\
         \x20 - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n",
    )
    .map
    .unwrap();
    let f = Filters::default();
    let time = async |key: &str| feature_task_time(&q, "p", &map, &f, key).await.unwrap();

    let export = time("export").await.unwrap();
    assert_eq!((export.feature.as_str(), export.tasks), ("export", 1));
    assert!((290.0..=310.0).contains(&export.median_secs), "{export:?}");
    assert!(time("save").await.is_none(), "over as soon as it starts");
    assert!(time("search").await.is_none(), "it has no success event");
    assert!(time("gone").await.is_none(), "it is not in the map");
}

/// Two reads side by side count each task once, and one that starts in the
/// days of the first and ends in those of the second keeps its whole length.
#[tokio::test]
async fn a_task_counts_once_whatever_the_days_read_together() {
    let evs: Vec<Event> = [5, 10, 25]
        .map(|days| days * 24 * 60)
        .into_iter()
        // Used once, done twice: 5 minutes later, then 10 minutes after.
        .flat_map(|limit| {
            [
                ev("$click", limit + 10),
                ev("export_done", limit + 5),
                ev("export_done", limit - 5),
            ]
        })
        .enumerate()
        .map(|(n, e)| mk(&e, n))
        .collect();
    let (_dir, _, time) = exporting(&evs, Limits::default()).await;
    assert_eq!(time.tasks, 6);
    // Three of 5 minutes and three of 15: the median is between the two.
    assert_eq!((time.median_secs, time.p90_secs), (600.0, 900.0));
}

/// The rows a query returns are limited: the durations do not go over them.
#[tokio::test]
async fn every_duration_counts_however_few_rows_a_query_returns() {
    // From 1 to 20 minutes, an hour apart.
    let evs: Vec<Event> = (1..=20)
        .flat_map(|mins| {
            let start = (mins + 1) * 60;
            [ev("$click", start), ev("export_done", start - mins)]
        })
        .enumerate()
        .map(|(n, e)| mk(&e, n))
        .collect();
    let limits = Limits {
        max_rows: 5,
        ..Limits::default()
    };
    let (_dir, _, time) = exporting(&evs, limits).await;
    assert_eq!((time.tasks, time.median_secs), (20, 630.0));
    assert!(
        (18.0 * 60.0..19.0 * 60.0).contains(&time.p90_secs),
        "{time:?}"
    );
}

/// The events of a month of a large app do not fit in the memory of a small
/// server: only those around a success are held.
#[tokio::test]
async fn the_events_far_from_a_success_are_not_held_in_memory() {
    let task = [ev("$click", 20), ev("export_done", 15)];
    let mut evs: Vec<Event> = task.iter().enumerate().map(|(n, e)| mk(e, n)).collect();
    evs.extend((0..24_000).map(|n| Event {
        // 1 kB each: three times the memory below.
        path: Some(format!("/{n:0>1000}")),
        ..mk(&ev("$pageview", 2 * 24 * 60), n)
    }));
    let limits = Limits {
        memory: 8 << 20,
        ..Limits::default()
    };
    let (_dir, q, time) = exporting(&evs, limits).await;
    assert_eq!((time.tasks, time.median_secs), (1, 300.0));
    let all = q
        .sql("p", "SELECT array_agg(path) AS paths FROM events")
        .await;
    assert!(matches!(all, Err(QueryError::TooBig)), "they would fit");
}
