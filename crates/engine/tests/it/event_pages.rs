//! The pages of the event list: every event once, whatever the sort.

use super::*;

/// 23 events of one second and 7 others, by three people.
fn same_second() -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let at = Utc::now() - Duration::hours(2);
    let evs: Vec<_> = (0..30)
        .map(|i| {
            let e = E {
                user: ["ana", "ben", "cleo"][i % 3],
                role: "member",
                session: "s",
                event: if i % 2 == 0 { "$pageview" } else { "saved" },
                mins_ago: 0,
                feature: None,
                release: "v1",
                props: "{}",
            };
            let later = if i < 23 { 0 } else { i as i64 };
            Event {
                timestamp: at + Duration::seconds(later),
                ..mk(&e, i)
            }
        })
        .collect();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

#[tokio::test]
async fn paging_shows_every_event_once_even_those_of_the_same_second() {
    let (_dir, q) = same_second();
    let f = Filters::default();
    for sort in [None, Some("event"), Some("person")] {
        let list = |eq: EventQuery| {
            let (q, f) = (&q, &f);
            async move { event_list(q, "p", f, None, &eq).await.unwrap() }
        };
        let base = EventQuery {
            sort: sort.map(str::to_owned),
            limit: 200,
            ..EventQuery::default()
        };
        let ids = |rows: &[openlens_engine::EventRow]| -> Vec<String> {
            rows.iter().map(|r| r.uuid.clone()).collect()
        };
        let all = ids(&list(base.clone()).await);
        assert_eq!(all.len(), 30);
        let mut paged = Vec::new();
        let mut eq = EventQuery { limit: 7, ..base };
        loop {
            let rows = list(eq.clone()).await;
            paged.extend(ids(&rows));
            let Some(last) = rows.last().filter(|_| paged.len() <= all.len()) else {
                break;
            };
            eq.before = Some(last.timestamp.clone());
            eq.before_id = Some(last.uuid.clone());
            eq.after = match sort {
                Some("event") => Some(last.event.clone()),
                Some(_) => Some(last.distinct_id.clone()),
                None => None,
            };
        }
        assert_eq!(paged, all, "{sort:?}");
    }
}

/// A person's page reads 90 days of events, without the ids it does not show.
#[tokio::test]
async fn the_events_of_a_person_are_read_without_their_ids() {
    let (_dir, q) = same_second();
    let q = q.failing_for_tests(&["uuid"]);
    let rows = openlens_engine::person_events(&q, "p", None, "ana", 200)
        .await
        .unwrap();
    assert_eq!(rows.len(), 10);
    assert!(rows.iter().all(|r| r.distinct_id == "ana"));
    assert!(rows.windows(2).all(|w| w[0].timestamp >= w[1].timestamp));
}
