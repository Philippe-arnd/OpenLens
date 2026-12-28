//! What a query is said to read (#1205): the days of the events it scans,
//! but for a scan held to a few event names.

use std::collections::BTreeSet;

use openlens_query::Reads;

use super::*;

#[tokio::test]
async fn a_query_is_noted_with_the_days_it_reads_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let events: Vec<_> = [1, 0]
        .iter()
        .flat_map(|ago| {
            ["$pageview", "paid"].map(|name| Event {
                event: name.into(),
                ..ev("a", name, *ago)
            })
        })
        .collect();
    let days = [0, 2].map(|n: usize| events[n].timestamp.date_naive().to_string());
    w.append(&events).unwrap();
    w.flush().unwrap();

    let reads = Reads::default();
    let q = QueryEngine::new(dir.path(), Limits::default()).noting(&reads);
    let (both, last) = (days.as_slice(), format!("date = '{}'", days[1]));
    let who = "SELECT count(DISTINCT distinct_id) AS n FROM";
    let none = &days[..0];
    for (sql, expected) in [
        (format!("{who} events"), both),
        (format!("{who} events WHERE {last}"), &days[1..]),
        (format!("{who} events WHERE event = 'paid'"), none),
        (format!("{who} events WHERE event IN ('paid', 'x')"), none),
        (format!("{who} events WHERE event = '$pageview'"), both),
        (format!("{who} events WHERE event <> 'paid'"), both),
        // A sub-query counts as well.
        (
            format!("SELECT ({who} events) AS n FROM events WHERE event = 'paid'"),
            both,
        ),
        (
            "SELECT count(DISTINCT person) AS n FROM person_day".into(),
            none,
        ),
    ] {
        q.sql("a", &sql).await.unwrap();
        let noted = reads.take();
        let expected: BTreeSet<String> = expected.iter().cloned().collect();
        assert_eq!(noted.len(), 1, "{sql}");
        assert_eq!(noted[0].event_days, expected, "{sql}");
        assert_eq!(noted[0].sql, sql);
    }
}
