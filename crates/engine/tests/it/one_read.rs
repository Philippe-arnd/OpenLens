//! Numbers of the board that share one read of the daily tables, or leave the
//! events for them: they are those of the separate reads they replace,
//! counted by hand, from the events and from the rolled-up days.

use chrono::Utc;
use openlens_engine::lifecycle::{By, lifecycle};
use openlens_engine::rollups::day_features;
use openlens_engine::{Filters, Window, board, revenue};
use openlens_event::Event;
use openlens_featuremap::{FeatureMap, parse};
use openlens_query::{QueryEngine, Reads};
use openlens_storage::rollup;

use super::lifecycle::{ev, store};

fn map() -> FeatureMap {
    parse(
        "roles:\n  - key: boss\n    match: [admin]\n  - key: member\n    match: [member]\n\
         features:\n  - key: shop\n    name: Shop\n    entry: { routes: ['/shop'] }\n    success: paid\n",
    )
    .map
    .unwrap()
}

/// Who came, their role, how many days ago, and whether they paid 10 EUR
/// the last time.
const CAME: [(&str, &str, &[i64], bool); 6] = [
    ("ann", "admin", &[70, 40, 3], true),
    ("bob", "member", &[50], false),
    // On both sides of the 30 days.
    ("cat", "admin", &[31, 29], true),
    ("dan", "member", &[2], false),
    ("visitor-1", "member", &[60], false),
    ("visitor-2", "member", &[10], false),
];

fn seed() -> Vec<Event> {
    let mut out = Vec::new();
    for (who, role, days, paid) in CAME {
        for (i, day) in days.iter().enumerate() {
            let session = format!("{who}-{day}");
            // An hour from the edge of a window.
            let mut add = |event: &str, minutes: i64, props: &str| {
                let at = day * 1_440 - 60 - minutes;
                let mut e = ev(who, event, &session, at, "/shop", props);
                e.role = Some(role.into());
                out.push(e);
            };
            if i == 0 && !who.starts_with("visitor") {
                add("$identify", 0, "{}");
            }
            add("$pageview", 1, "{}");
            if paid && i + 1 == days.len() {
                add("paid", 2, r#"{"revenue":10,"currency":"EUR"}"#);
            }
        }
    }
    out
}

async fn roll_up(root: &std::path::Path, q: &QueryEngine, map: &FeatureMap) {
    let features = day_features(Some((map, 1)));
    let closed = rollup::missing(root, "p", Utc::now()).unwrap();
    assert!(closed.len() >= 6, "{closed:?}");
    for d in closed {
        let day = d.to_string();
        let tables = q.rollup_day("p", &day, None, &features).await.unwrap();
        assert!(rollup::write(root, "p", d, rollup::erasures(root, "p"), &tables).unwrap());
    }
}

async fn check(q: &QueryEngine, map: &FeatureMap, from: &str) {
    // The role, the users of 30 days, those of 90, the visitors of 30 days,
    // the users of the week, and the euros paid.
    for (role, month, known, visitors, week, euros) in
        [(None, 3, 4, 1, 2, 20.0), (Some("boss"), 2, 2, 0, 1, 20.0)]
    {
        let f = Filters {
            role: role.map(Into::into),
            window: Window::Rolling,
            ..Filters::default()
        };
        let reads = Reads::default();
        let noted = q.noting(&reads);
        let b = board(&noted, "p", &f, Some((map, 1))).await.unwrap();
        // The visitors of older days are not grouped to be left out after.
        let people = reads
            .take()
            .into_iter()
            .find(|r| r.sql.contains("AS known"));
        let sql = people.unwrap().sql;
        assert!(sql.contains("WHERE is_user(distinct_id) OR ("), "{sql}");
        let u = &b.users;
        let counted = (u.mau, u.known, u.anonymous, u.wau);
        assert_eq!(counted, (month, known, visitors, week), "{from}, {role:?}");
        let w = b.window.as_ref().unwrap();
        assert_eq!(
            (w.current.users, w.previous.as_ref().unwrap().users),
            (week, 0),
            "{from}"
        );

        let r = revenue(q, "p", Some(map), &f).await.unwrap().unwrap();
        let t = &r.totals[0];
        assert_eq!((t.total, t.payers), (euros, 2), "{from}, {role:?}");
        let each = euros / month as f64;
        assert!((t.per_active_user - each).abs() < 1e-9, "{from}: {t:?}");
    }

    // One new account, and two people from before: one came this week, the
    // other has not come for longer than the churn window.
    let f = Filters::default();
    for by in [By::None, By::Role] {
        let l = lifecycle(q, "p", Some((map, 1)), &f, by).await.unwrap();
        let old = l.total.existing.clone().unwrap();
        assert_eq!((old.active, old.retained_7d, old.churned), (2, 1, 1));
        let stages: Vec<_> = l.total.stages.iter().map(|s| (s.key, s.people)).collect();
        // Somebody pays, but no new account does.
        let expected = [
            ("visitor", 1),
            ("account", 1),
            ("activated", 0),
            ("paid", 0),
            ("retained", 0),
        ];
        assert_eq!(stages, expected, "{from}, {by:?}");
        if by == By::Role {
            let of = |role: &str| {
                let g = l.groups.iter().find(|g| g.value == role).unwrap();
                let accounts = g.stages.iter().find(|s| s.key == "account").unwrap();
                (accounts.people, g.existing.as_ref().unwrap().active)
            };
            assert_eq!((of("boss"), of("member")), ((0, 2), (1, 0)), "{from}");
        }
    }
}

#[tokio::test]
async fn one_read_gives_the_numbers_of_the_reads_it_replaces() {
    let (dir, q) = store(&seed());
    let map = map();
    check(&q, &map, "the events").await;
    roll_up(dir.path(), &q, &map).await;
    check(&q, &map, "the daily tables").await;
}
