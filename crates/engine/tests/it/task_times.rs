//! How long the tasks of one feature take, for its page (#1198).

use super::*;
use openlens_engine::feature_task_time;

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
