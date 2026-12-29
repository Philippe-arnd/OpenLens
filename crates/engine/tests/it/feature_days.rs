//! A feature's health counts the closed days from their daily tables
//! (D-038, D-054), and gives the numbers of their events, with and without
//! people measured anonymously. Read from the events, a month of a large
//! app on a small server is over the time limit of a query.

use std::collections::BTreeSet;

use chrono::{DateTime, Duration, NaiveTime, Utc};
use openlens_engine::commands::features::{Health, HealthInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::feature_health::FeatureHealth;
use openlens_engine::rollups::day_features;
use openlens_event::Event;
use openlens_featuremap::{FeatureMap, parse};
use openlens_query::Reads;
use openlens_storage::{FlushPolicy, Writer, rollup};
use serde_json::to_value;

use super::anonymous_users::identity;
use super::lifecycle::ev;
use super::maintenance::TestHost;

/// A piece of each query that reads the closed days from their tables.
const MOVED: &[&str] = &[
    "AS came",
    "WITH used AS",
    "AS prev_completed",
    "count(DISTINCT who) AS active",
];

/// Two features with a success event.
fn map() -> FeatureMap {
    parse(
        "roles:\n  - key: member\n    match: [member]\n  - key: admin\n    match: [admin]\n\
         features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    success: search_done\n\
         \x20 - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n    success: export_done\n",
    )
    .map
    .unwrap()
}

/// Seven people on eight days of the 60, three of them measured anonymously
/// when `anonymous`, and a visitor. Some use search, some of them reach its
/// success, one meets an error, and one reaches the success of the other
/// feature while they use it.
fn seed(project: &str, anonymous: bool) -> Vec<Event> {
    let now = Utc::now();
    let mut evs: Vec<Event> = Vec::new();
    let mut add = |who: &str, session: &str, at: DateTime<Utc>, event: &str, path: &str| {
        let role = if who.ends_with(['0', '2', '4']) {
            "member"
        } else {
            "admin"
        };
        evs.push(Event {
            uuid: format!("e{}", evs.len()),
            project: project.into(),
            timestamp: at,
            received_at: at,
            role: Some(role.into()),
            feature: (event == "export_done").then(|| "search".into()),
            ..ev(who, event, session, 0, path, "{}")
        });
    };
    for (i, days) in [0, 1, 4, 11, 29, 31, 38, 59].into_iter().enumerate() {
        let at = |minutes: i64| now - Duration::days(days) - Duration::minutes(50 - minutes);
        for n in 0..6 {
            let (who, first) = if anonymous && n < 3 {
                (format!("cku_{:020x}", days * 16 + n), "$pageview")
            } else {
                (format!("user-{n}"), "$identify")
            };
            let s = format!("s-{days}-{n}");
            add(&who, &s, at(0), first, "/");
            let turn = (n as usize + i) % 3;
            if turn != 0 {
                add(&who, &s, at(1), "$pageview", "/search");
            }
            if turn == 1 {
                add(&who, &s, at(2), "search_done", "/search");
            }
            if n == 4 {
                add(&who, &s, at(3), "$error", "/search");
            }
            if n == 5 {
                add(&who, &s, at(4), "export_done", "/search");
            }
        }
        // Who comes and never uses it, then a visitor who does.
        add("user-9", &format!("s-{days}-9"), at(0), "$identify", "/");
        let visitor = format!("visitor-{days}");
        add(&visitor, &visitor, at(5), "$pageview", "/search");
        // A session over midnight, on two days of the tables.
        let day = (now - Duration::days(days)).date_naive();
        let midnight = day.and_time(NaiveTime::MIN).and_utc();
        if days > 0 && days < 59 {
            let (s, minute) = (format!("over-{days}"), Duration::minutes(1));
            add("user-3", &s, midnight - minute, "$pageview", "/search");
            add("user-3", &s, midnight + minute, "search_done", "/search");
        }
    }
    // On both sides of where each window starts, on the same day or not.
    for days in [30, 60] {
        for minutes in [-40, 40] {
            let at = now - Duration::days(days) + Duration::minutes(minutes);
            add("user-5", &format!("end{at}"), at, "search_done", "/search");
        }
    }
    // Still open: its task counts in no window.
    let at = now - Duration::minutes(5);
    add("user-4", "open", at, "search_done", "/search");
    evs
}

async fn health(host: &TestHost, project: &str) -> FeatureHealth {
    let input = HealthInput {
        project: project.into(),
        key: "search".into(),
        environment: None,
    };
    Health::run(host, &Caller::default(), input).await.unwrap()
}

#[tokio::test]
async fn the_daily_tables_give_a_feature_the_numbers_of_its_events() {
    for anonymous in [false, true] {
        let (mut host, p) = TestHost::new();
        let evs = seed(&p.id, anonymous);
        let (mut w, _) = Writer::open(host.data_dir(), FlushPolicy::default()).unwrap();
        w.append(&evs).unwrap();
        w.flush().unwrap();
        if anonymous {
            host.set_identity(identity(host.data_dir(), &p.id, &evs).await);
        }
        host.set_map(map());

        let events = health(&host, &p.id).await;
        assert!(events.unread.is_empty(), "{:?}", events.unread);
        let (u, e) = (&events.measures.use_, &events.measures.errors);
        let done = events.measures.completion.as_ref().unwrap();
        let (now, before) = u.success.unwrap();
        for share in [u.share, u.prev_share] {
            assert!(share.is_some_and(|s| s > 0.0 && s < 1.0), "{share:?}");
        }
        for (what, n) in [
            ("users", u.users),
            ("users before", u.prev_users),
            ("uses", u.uses),
            ("success", now),
            ("success before", before),
            ("roles", events.roles.len() as i64 - 1),
            ("sessions with an error", e.with_errors),
            ("the same before", e.prev_with_errors),
            ("sessions without one", e.sessions - e.with_errors),
            ("completed", done.completed),
            ("completed before", done.prev_completed),
            ("not completed", done.sessions - done.completed),
        ] {
            assert!(n > 0, "{what}: {n}, anonymous: {anonymous}");
        }

        let closed = rollup::missing(host.data_dir(), &p.id, Utc::now()).unwrap();
        host.roll_up(&p.id, &day_features(Some((&map(), 1)))).await;
        let reads = Reads::default();
        host.note_reads(&reads);
        let tables = health(&host, &p.id).await;
        let (tables, events) = (to_value(&tables).unwrap(), to_value(&events).unwrap());
        assert_eq!(tables, events, "anonymous: {anonymous}");

        // The day a window starts in is cut at an instant: always from its
        // events. Every other closed day never is.
        let starts = [30, 60].map(|d| (Utc::now() - Duration::days(d)).date_naive());
        let closed: BTreeSet<String> = closed
            .iter()
            .filter(|d| !starts.contains(d))
            .map(ToString::to_string)
            .collect();
        assert!(closed.len() > 5, "{closed:?}");
        let reads = reads.take();
        for sql in MOVED {
            let mut n = 0;
            for r in reads.iter().filter(|r| r.sql.contains(sql)) {
                n += 1;
                let days = &r.event_days;
                assert!(days.is_disjoint(&closed), "{sql}: {days:?}");
            }
            assert!(n > 0, "no query has {sql}");
        }
    }
}
