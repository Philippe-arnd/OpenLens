//! What a board reads of the days that are over (#1205): their daily
//! tables, never their events, but for the queries named in [`ALLOWED`]
//! for its home page, and in [`ALLOWED_ON_DEMAND`] for its other parts. The
//! filter bar of the other pages and People › Retention read none (D-267).
//!
//! It is what makes a board cost the same at 7 and at 90 days, and no time
//! measured on a shared runner would show that it stopped being true.

use chrono::NaiveDate;
use openlens_engine::card_curves::{self, Drawn};
use openlens_engine::{
    Long, Window, board_aside, board_detail, board_reusing, churn, filter_options,
    retention_cohorts, rhythm, rollups::day_features, use_shape,
};
use openlens_featuremap::FeatureMap;
use openlens_query::{QueryReads, Reads};
use openlens_storage::rollup;

use super::*;

/// The queries that still read the events of closed days: a piece of their
/// SQL, and why. Take a line away when its query is served from the daily
/// tables. A new block never adds one: it reads the daily tables, or goes on
/// its own page (AGENTS.md, rule 18).
///
/// Reads of a few named events are not concerned (`openlens_query::Reads`).
const ALLOWED: &[(&str, &str)] = &[
    (
        "is_user(distinct_id) LIMIT 3",
        "who uses the app: stops at the third user",
    ),
    ("'\"$sw\":'", "capture coverage: page views per route"),
    (
        "$lib_version",
        "capture coverage: page views per SDK version",
    ),
];

/// The same for the parts of a board that its home page does not show
/// (#1198, #1318), computed when another page or the whole board asks.
const ALLOWED_ON_DEMAND: &[(&str, &str)] = &[
    (
        "near AS (SELECT x.* FROM half JOIN",
        "task times: the events of the half hour before a success, in no daily table",
    ),
    (
        "SELECT DISTINCT distinct_id, date FROM raw_events",
        "linked visits: held to the ids of `person_aliases`, sessions or not",
    ),
    ("string_to_array(flags", "flags: in no daily table"),
    (
        "last_value(plan ORDER BY timestamp)",
        "each person's plan: in no daily table",
    ),
    (
        "SELECT plan, count(DISTINCT distinct_id)",
        "people per plan: in no daily table",
    ),
];

/// The queries that the home page and the parts both start with: which days
/// have their tables, and whether anyone is identified.
const SHARED: [&str; 2] = [
    "count(map_version) AS versioned",
    "FROM persons WHERE NOT internal",
];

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
                ("entry_saved", "/write", r#"{"revenue":5}"#),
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

/// Roll up every closed day, as the server's background pass does.
async fn roll_up(root: &std::path::Path, map: &FeatureMap) {
    let q = QueryEngine::new(root, Limits::default());
    let features = day_features(Some((map, 1)));
    let closed = rollup::missing(root, "p", Utc::now()).unwrap();
    assert_eq!(closed.len(), 4, "{closed:?}");
    for d in closed {
        let tables = q
            .rollup_day("p", &d.to_string(), None, &features)
            .await
            .unwrap();
        assert!(rollup::write(root, "p", d, rollup::erasures(root, "p"), &tables).unwrap());
    }
}

/// Check that none of the queries `left` of `part` reads the events of a
/// closed day, but for those `allowed`, and that each of these still does.
fn check(part: &str, mut left: Vec<QueryReads>, allowed: &[(&str, &str)]) {
    let last = rollup::last_closed(Utc::now()).to_string();
    left.retain(|r| r.event_days.iter().any(|d| *d <= last));

    let unused: Vec<_> = allowed
        .iter()
        .filter(|(sql, _)| !left.iter().any(|r| r.sql.contains(sql)))
        .collect();
    left.retain(|r| !allowed.iter().any(|(sql, _)| r.sql.contains(sql)));
    // The end of a query holds its own tables and filters: the start is
    // often the list of the columns of the feature map's projection.
    let named: Vec<String> = left
        .iter()
        .map(|r| {
            let n = r.sql.chars().count();
            let start: String = r.sql.chars().take(300).collect();
            let end: String = r.sql.chars().skip(n.saturating_sub(500).max(300)).collect();
            format!("{:?}\n  {start} [...] {end}", r.event_days)
        })
        .collect();
    assert!(
        named.is_empty() && unused.is_empty(),
        "{} queries of {part} read the events of days that are over, instead of \
         their daily tables:\n{}\nIn the list, and read nothing any more: {unused:?}",
        named.len(),
        named.join("\n")
    );
}

#[tokio::test]
async fn a_board_reads_closed_days_from_the_daily_tables() {
    let dir = seed();
    let map = map();
    roll_up(dir.path(), &map).await;
    let reads = Reads::default();
    let q = QueryEngine::new(dir.path(), Limits::default()).noting(&reads);
    let (mut home, mut parts) = (Vec::new(), Vec::new());
    // The board page as it opens, in UTC and off it, the rolling hours, then
    // the fixed windows of the alerts, the goals and the digest.
    for (window, tz) in [
        (Window::DEFAULT_PAGE, "Europe/Paris"),
        (Window::DEFAULT_PAGE, "UTC"),
        (Window::Rolling, "Europe/Paris"),
        (Window::Fixed, "UTC"),
    ] {
        let f = Filters {
            tz: tz.into(),
            window,
            ..Filters::default()
        };
        let m = Some((&map, 1));
        let long = Long::of(&q, "p", &f, Some(1)).await;
        let b = board_reusing(&q, "p", &f, m, None, &long).await.unwrap();
        // The server computes it with the home page.
        let revenue = openlens_engine::revenue(&q, "p", Some(&map), &f).await;
        assert!(revenue.unwrap().is_some());
        home.extend(reads.take());
        let aside = board_aside(&q, "p", &f, m, &b, &long).await.unwrap();
        aside.all_read().unwrap();
        board_detail(&q, "p", &f, m, &b, &aside).await.unwrap();
        parts.extend(reads.take());
    }
    // Opening the home page runs no query of the parts it does not show.
    let twice: Vec<&str> = parts
        .iter()
        .map(|r| r.sql.as_str())
        .filter(|sql| home.iter().any(|h| h.sql == *sql))
        .filter(|sql| !SHARED.iter().any(|s| sql.contains(s)))
        .collect();
    assert!(!parts.is_empty() && twice.is_empty(), "{twice:#?}");
    check("the home page", home, ALLOWED);
    check("the parts on demand", parts, ALLOWED_ON_DEMAND);
}

/// The filter bar is on most pages (#329), and People › Retention covers
/// 90 days (#619): on a large app, neither can read them event by event.
#[tokio::test]
async fn the_filter_bar_and_the_retention_page_read_closed_days_from_the_daily_tables() {
    let dir = seed();
    let map = map();
    roll_up(dir.path(), &map).await;
    let reads = Reads::default();
    let q = QueryEngine::new(dir.path(), Limits::default()).noting(&reads);
    let of = |role: Option<&str>| Filters {
        role: role.map(Into::into),
        tz: "Europe/Paris".into(),
        ..Filters::default()
    };

    // The map has changed since these days were rolled up: the one in force
    // names the role.
    let renamed = parse(
        "roles:\n  - key: staff\n    match: [member]\n\
         features:\n  - key: write\n    name: Write\n    entry: { routes: ['/write'] }\n",
    )
    .map
    .unwrap();
    for role in [None, Some("staff")] {
        let bar = filter_options(&q, "p", &of(role), Some(&renamed))
            .await
            .unwrap();
        let roles: Vec<_> = bar
            .roles
            .iter()
            .map(|r| (r.role.as_deref(), r.users))
            .collect();
        assert_eq!(roles, [(Some("staff"), 2)]);
        assert_eq!(bar.newest_releases.len(), 1, "{role:?}");
    }
    check("the filter bar", reads.take(), &[]);

    // Nor do the cohorts need the days rolled up with this map.
    for role in [None, Some("staff")] {
        let m = Some((&renamed, 2));
        let cohorts = retention_cohorts(&q, "p", &of(role), m).await.unwrap();
        assert!(!cohorts.is_empty(), "{role:?}");
    }
    check("the cohorts with a newer map", reads.take(), &[]);

    let m = Some((&map, 1));
    for role in [None, Some("member")] {
        let f = of(role);
        let cohorts = retention_cohorts(&q, "p", &f, m).await.unwrap();
        let stay = churn::stay(&q, "p", Some(&map), &f).await.unwrap();
        let rhythm = rhythm::read(&q, "p", m, &f, true).await.unwrap();
        let ask = use_shape::Ask {
            groups: true,
            ..use_shape::Ask::default()
        };
        let shape = use_shape::read(&q, "p", m, &f, ask).await.unwrap();
        assert!(!cohorts.is_empty() && shape.is_some());
        assert_eq!((stay.users, rhythm.app.used_by), (2, 2), "{role:?}");
    }
    check("the Retention page", reads.take(), &[]);
}

/// The curve of a card of Next actions (#1321) reads no event at all, and a
/// day that was not measured is no zero.
#[tokio::test]
async fn the_curve_of_a_card_reads_the_daily_tables_only() {
    let dir = seed();
    let map = map();
    roll_up(dir.path(), &map).await;
    let reads = Reads::default();
    let q = QueryEngine::new(dir.path(), Limits::default()).noting(&reads);
    let feature = |key: &str| Drawn::Feature(key.into());
    let kpi = |key: &str| Drawn::Kpi(key.into());
    let measured = [3, 18, 25, 27];
    for (what, share, value) in [
        (feature("write"), false, 2.0),
        // Measured, and nobody used it.
        (feature("unused"), false, 0.0),
        (kpi("dau"), false, 2.0),
        (kpi("error_rate"), true, 1.0),
        (kpi("bounce_rate"), true, 0.0),
        (kpi("task_completion"), true, 1.0),
    ] {
        let curve = card_curves::read(&q, "p", Some((&map, 1)), &what, Utc::now())
            .await
            .unwrap()
            .unwrap();
        assert_eq!((curve.days.len(), curve.previous.len()), (28, 28));
        assert_eq!(curve.share, share, "{what:?}");
        for (i, p) in curve.days.iter().enumerate() {
            let wanted = measured.contains(&i).then_some(value);
            assert_eq!(p.value, wanted, "{what:?} on {}", p.day);
        }
        assert!(curve.previous.iter().all(|p| p.value.is_none()), "{what:?}");
    }
    // Rolled up with another map, the days say nothing of a feature.
    for (what, version) in [(feature("write"), 2), (kpi("mau"), 1)] {
        let curve = card_curves::read(&q, "p", Some((&map, version)), &what, Utc::now()).await;
        assert_eq!(curve.unwrap(), None, "{what:?}");
    }
    let events: Vec<_> = reads
        .take()
        .into_iter()
        .filter(|r| !r.event_days.is_empty())
        .map(|r| r.sql)
        .collect();
    assert!(events.is_empty(), "{events:#?}");
}
