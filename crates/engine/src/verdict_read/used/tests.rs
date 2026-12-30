#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use openlens_event::Event;
use openlens_featuremap::FeatureMap;
use openlens_query::{Limits, QueryEngine};
use openlens_storage::rollup;

use crate::verdict::{BETTER, Check, Report, WORSE, counts};
use crate::verdict_read::{Against, Scope, compare_release};
use crate::whole::tests::{engine, event};

const MAP: &str = "features:\n  - key: reports\n    name: Reports\n    entry: { routes: ['/reports'] }\n  - key: search\n    name: Search\n    success: found\n    entry: { routes: ['/search'] }\n  - key: fax\n    name: Fax\n    stage: retiring\n    entry: { routes: ['/fax'] }\n";

/// People per release, one session each.
const PEOPLE: usize = 40;

/// What the first people of a release do: open the reports and the fax, meet
/// an error on the search, and wait for a slow page.
struct Release {
    name: &'static str,
    hours: i64,
    reports: usize,
    fax: usize,
    errors: usize,
    slow: usize,
}

fn events(r: &Release) -> Vec<Event> {
    let mut out = Vec::new();
    for i in 0..PEOPLE {
        let (who, session) = (format!("u{i}"), format!("{}-s{i}", r.name));
        let mut add = |name: &str, path: &str, props: &str| {
            let e = event(&who, &session, name);
            let ts = e.timestamp - chrono::Duration::hours(r.hours);
            out.push(Event {
                uuid: format!("{}{path}", e.uuid),
                timestamp: ts,
                received_at: ts,
                path: Some(path.into()),
                release: Some(r.name.into()),
                properties: props.into(),
                ..e
            });
        };
        add("$pageview", "/search", "{}");
        add("found", "/search", "{}");
        if i < r.reports {
            add("$pageview", "/reports", "{}");
        }
        if i < r.fax {
            add("$pageview", "/fax", "{}");
        }
        if i < r.errors {
            add("$error", "/search", r#"{"$message":"No index"}"#);
        }
        let ms = if i < r.slow { 9000 } else { 900 };
        let lcp = format!(r#"{{"$name":"LCP","$value":{ms},"$rating":"good"}}"#);
        add("$vital", "/search", &lcp);
    }
    out
}

/// v2 is used less, breaks the search and is slow.
fn seeded() -> Vec<Event> {
    let mut out = events(&Release {
        name: "v1",
        hours: 72,
        reports: 36,
        fax: 36,
        errors: 0,
        slow: 0,
    });
    out.extend(events(&Release {
        name: "v2",
        hours: 30,
        reports: 2,
        fax: 2,
        errors: 36,
        slow: 36,
    }));
    out
}

async fn report(q: &QueryEngine, map: &FeatureMap, against: &Against) -> Report {
    let r = crate::releases::releases(q, "p", "UTC", Some("production"), &[], &[]);
    let r = r.await.unwrap();
    let scope = Scope {
        environment: "production",
        tz: &r.timezone,
        map: Some((map, 1)),
        goals: &[],
        touched: &HashMap::new(),
    };
    let now = chrono::Utc::now();
    let report = compare_release(q, "p", scope, &r.releases, "v2", against, now).await;
    report.unwrap().unwrap()
}

fn check<'a>(r: &'a Report, kind: &str, key: &str) -> &'a Check {
    let found = r.checks.iter().find(|c| c.kind == kind && c.key == key);
    found.unwrap_or_else(|| panic!("{kind} {key} in {:?}", r.checks))
}

/// The numbers counted by hand, with the clear changes among them.
fn as_planned(r: &Report) {
    let of = |kind: &str, key: &str| {
        let c = check(r, kind, key);
        let n = |share: f64, of: Option<i64>| (share * of.unwrap() as f64).round() as i64;
        (n(c.previous.unwrap(), c.n_previous), n(c.current, c.n))
    };
    assert_eq!(of("use", "reports"), (36, 2));
    assert_eq!(of("use", "search"), (40, 40));
    assert_eq!(of("feature_errors", "search"), (0, 36));
    assert_eq!(of("feature_errors", "reports"), (0, 0));
    assert_eq!(of("performance", "performance"), (40, 4));

    let clear = |kind: &str, key: &str| check(r, kind, key).clear;
    assert_eq!(clear("use", "reports"), Some(WORSE));
    assert_eq!(clear("use", "search"), None);
    assert_eq!(clear("feature_errors", "search"), Some(WORSE));
    assert_eq!(clear("performance", "performance"), Some(WORSE));
    // Fewer people send a fax, as wanted or not: it has no better side.
    let fax = check(r, "use", "fax");
    assert!(fax.interval.is_some_and(|(_, high)| high < 0.0), "{fax:?}");
    assert_eq!((fax.higher_is_better, fax.clear), (None, None));

    let c = counts(&r.checks);
    let given = (r.better, r.worse, r.unclear, r.without_range);
    assert_eq!(given, (c.better, c.worse, c.unclear, c.without_range));
    assert!(r.checks.iter().all(|c| c.clear != Some(BETTER)), "{r:?}");
    assert_eq!(r.better, 0);
}

#[tokio::test]
async fn use_errors_and_performance_are_the_same_from_the_events_and_the_daily_tables() {
    let map = openlens_featuremap::parse(MAP).map.unwrap();
    let limits = Limits::default();
    let (dir, q) = engine(&seeded(), limits.max_rows);
    let v1 = Against::Release("v1".into());
    for against in [&v1, &Against::Days(7)] {
        as_planned(&report(&q, &map, against).await);
    }

    let features = crate::rollups::day_features(Some((&map, 1)));
    let days = rollup::missing(dir.path(), "p", chrono::Utc::now()).unwrap();
    assert!(!days.is_empty(), "v1 is on a closed day");
    for d in days {
        let label = d.format("%Y-%m-%d").to_string();
        let tables = q.rollup_day("p", &label, None, &features).await.unwrap();
        let erased = rollup::erasures(dir.path(), "p");
        assert!(rollup::write(dir.path(), "p", d, erased, &tables).unwrap());
    }
    let q = QueryEngine::new(dir.path(), limits);
    for against in [&v1, &Against::Days(7)] {
        as_planned(&report(&q, &map, against).await);
    }
}
