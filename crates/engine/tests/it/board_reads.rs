//! What a board reads of the days that are over (#1205): their daily
//! tables, never their events, but for the queries named in [`ALLOWED`].
//!
//! It is what makes a board cost the same at 7 and at 90 days, and no time
//! measured on a shared runner would show that it stopped being true.

use chrono::NaiveDate;
use openlens_engine::{Window, rollups::day_features};
use openlens_featuremap::FeatureMap;
use openlens_query::{QueryReads, Reads};
use openlens_storage::rollup;

use super::*;

/// The queries that still read the events of closed days: a piece of their
/// SQL, and why. Take a line away when its query is served from the daily
/// tables. A new block never adds one: it reads the daily tables, or goes on
/// its own page (AGENTS.md).
const ALLOWED: [(&str, &str); 0] = [];

/// Every optional part of a board has something to compute.
fn map() -> FeatureMap {
    parse(
        "roles:\n  - key: member\n    match: [member]\n\
         plans:\n  - key: free\n    match: [free]\n    paid: false\n  - key: pro\n    match: [pro]\n\
         features:\n  - key: write\n    name: Write\n    entry: { routes: ['/write'] }\n\
         \x20   steps: [open_editor, fill_section]\n    success: entry_saved\n\
         \x20 - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    success: search_done\n",
    )
    .map
    .unwrap()
}

/// The days that hold events: today, and four closed ones over a month.
fn days() -> [NaiveDate; 5] {
    let now = Utc::now();
    let last = rollup::last_closed(now);
    [0, 2, 9, 24]
        .map(|n| last - Duration::days(n))
        .into_iter()
        .chain([now.date_naive()])
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

/// On each day, two users and a visitor who go through the whole app.
fn seed() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut evs = Vec::new();
    for day in days() {
        for (user, plan) in [("ann", "free"), ("bob", "pro"), ("visitor", "free")] {
            let events = [
                ("$identify", "/", "{}"),
                ("$pageview", "/write", "{}"),
                ("open_editor", "/write", "{}"),
                ("fill_section", "/write", "{}"),
                ("entry_saved", "/write", "{}"),
                ("$pageview", "/search", "{}"),
                ("search_done", "/search", "{}"),
                ("$error", "/search", r#"{"$message":"x"}"#),
                (
                    "$vital",
                    "/search",
                    r#"{"$name":"LCP","$value":5200,"$rating":"poor"}"#,
                ),
            ];
            for (n, (event, path, props)) in events.into_iter().enumerate() {
                if user == "visitor" && event == "$identify" {
                    continue;
                }
                let e = E {
                    user,
                    role: "member",
                    session: "",
                    event,
                    mins_ago: 0,
                    feature: None,
                    release: "v1",
                    props,
                };
                // Just after midnight: today's are in the past.
                let ts = day.and_hms_opt(0, 0, n as u32).unwrap().and_utc();
                evs.push(Event {
                    uuid: format!("{user}-{day}-{n}"),
                    session_id: Some(format!("{user}-{day}")),
                    timestamp: ts,
                    received_at: ts,
                    path: Some(path.into()),
                    plan: Some(plan.into()),
                    ..mk(&e, n)
                });
            }
        }
    }
    w.append(&evs).unwrap();
    w.flush().unwrap();
    dir
}

/// The queries of the board page and of the fixed windows (alerts, goals,
/// the digest), in `tz`, that read the events of a closed day.
async fn on_closed_days(root: &std::path::Path, map: &FeatureMap, tz: &str) -> Vec<QueryReads> {
    let reads = Reads::default();
    let q = QueryEngine::new(root, Limits::default()).noting(&reads);
    for window in [Window::Rolling, Window::Fixed] {
        let f = Filters {
            tz: tz.into(),
            window,
            ..Filters::default()
        };
        board(&q, "p", &f, Some((map, 1))).await.unwrap();
    }
    let last = rollup::last_closed(Utc::now()).to_string();
    let mut all = reads.take();
    all.retain(|r| r.event_days.iter().any(|d| *d <= last));
    all
}

#[tokio::test]
async fn a_board_reads_closed_days_from_the_daily_tables() {
    let dir = seed();
    let root = dir.path();
    let map = map();
    // Without the tables, the events of these days are all there is: the
    // reads of closed days are seen.
    let before = on_closed_days(root, &map, "UTC").await.len();

    let q = QueryEngine::new(root, Limits::default());
    let features = day_features(Some((&map, 1)));
    let closed = rollup::missing(root, "p", Utc::now()).unwrap();
    assert_eq!(closed.len(), 4, "{closed:?}");
    for d in closed {
        let tables = q
            .rollup_day("p", &d.to_string(), None, &features)
            .await
            .unwrap();
        assert!(rollup::write(root, "p", d, rollup::generation(), &tables).unwrap());
    }

    let mut left = on_closed_days(root, &map, "UTC").await;
    assert!(left.len() < before, "{} of {before}", left.len());
    left.extend(on_closed_days(root, &map, "Europe/Paris").await);

    let unused: Vec<_> = ALLOWED
        .iter()
        .filter(|(sql, _)| !left.iter().any(|r| r.sql.contains(sql)))
        .collect();
    left.retain(|r| !ALLOWED.iter().any(|(sql, _)| r.sql.contains(sql)));
    left.sort_by(|a, b| a.sql.cmp(&b.sql));
    left.dedup_by(|a, b| a.sql == b.sql);
    let named: Vec<String> = left
        .iter()
        .map(|r| {
            let sql: String = r.sql.chars().take(700).collect();
            format!("{:?}\n  {sql}", r.event_days)
        })
        .collect();
    assert!(
        named.is_empty(),
        "{} queries of the board read the events of days that are over, instead of \
         their daily tables:\n{}",
        named.len(),
        named.join("\n")
    );
    assert!(unused.is_empty(), "no query does this any more: {unused:?}");
}
