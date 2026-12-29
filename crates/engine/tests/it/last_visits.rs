//! Reads of the last visit of each person, on a small server.

use openlens_query::QueryError;

use super::*;

/// The Churn page looks for the last event of each person among those of 90
/// days, which do not fit in the memory of a small server: only one row per
/// person is held.
#[tokio::test]
async fn the_events_before_a_last_visit_are_not_held_in_memory() {
    let ev = |event, mins_ago| E {
        user: "ann",
        role: "member",
        session: "last",
        event,
        mins_ago,
        feature: None,
        release: "v1",
        props: "{}",
    };
    let day = 24 * 60;
    let mut evs = vec![Event {
        path: Some("/goodbye".into()),
        ..mk(&ev("$pageview", 20 * day), 0)
    }];
    evs.extend((1..=24_000).map(|n| Event {
        // 1 kB each: three times the memory below.
        path: Some(format!("/{n:0>1000}")),
        ..mk(&ev("$pageview", 21 * day), n)
    }));
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let limits = Limits {
        memory: 8 << 20,
        ..Limits::default()
    };
    let q = QueryEngine::new(dir.path(), limits);

    let left =
        openlens_engine::churned_sessions(&q, "p", None, &Filters::default(), "/goodbye").await;
    let sessions: Vec<String> = left
        .unwrap()
        .into_iter()
        .map(|(session, _)| session)
        .collect();
    assert_eq!(sessions, ["last"]);
    let all = q
        .sql("p", "SELECT array_agg(path) AS paths FROM events")
        .await;
    assert!(matches!(all, Err(QueryError::TooBig)), "they would fit");
}
