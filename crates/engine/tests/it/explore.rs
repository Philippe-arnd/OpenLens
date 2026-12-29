//! The win-back flags (#269): who came back is counted, whatever the length
//! of the flag's list, and a failed read is not nobody (rule 11). The Live
//! page (#228) reads the day only when nobody came (#1227).

use openlens_engine::commands::explore::{FlagAudience, FlagAudiences, FlagAudiencesInput};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_meta::Project;
use openlens_query::Reads;
use openlens_storage::rollup;

use super::*;
use crate::lifecycle::{ev, store};
use crate::maintenance::TestHost;

/// Save a flag that lists `ids`.
fn list(h: &TestHost, p: &Project, key: &str, ids: &[String]) {
    let flag = serde_json::json!({"key": key, "enabled": true, "rollout": 100, "users": ids});
    h.meta().save_flag(&p.id, key, &flag.to_string()).unwrap();
}

/// A page view of each of `who`, with how many minutes ago.
fn visits<'a>(h: &TestHost, p: &Project, who: impl IntoIterator<Item = (&'a str, i64)>) {
    let visit = |(n, (user, mins_ago))| {
        let e = E {
            user,
            role: "member",
            session: "s1",
            event: "$pageview",
            mins_ago,
            feature: None,
            release: "v1",
            props: "{}",
        };
        Event {
            project: p.id.clone(),
            ..mk(&e, n)
        }
    };
    let evs: Vec<Event> = who.into_iter().enumerate().map(visit).collect();
    let (mut w, _) = Writer::open(h.data_dir(), FlushPolicy::default()).unwrap();
    w.append(&evs).unwrap();
    w.flush().unwrap();
}

/// A project whose flag lists `users` people, the last of them active now.
fn seeded(users: usize) -> (TestHost, Project) {
    let (h, p) = TestHost::new();
    let ids: Vec<String> = (0..users).map(|n| format!("u{n}")).collect();
    list(&h, &p, "back", &ids);
    visits(&h, &p, [(ids.last().unwrap().as_str(), 5)]);
    (h, p)
}

async fn read(h: &TestHost, p: &Project) -> Result<Vec<FlagAudience>, Error> {
    let input = FlagAudiencesInput {
        project: p.id.clone(),
        filters: None,
    };
    FlagAudiences::run(h, &Caller::default(), input).await
}

#[tokio::test]
async fn who_came_back_is_counted_however_long_the_list() {
    let (h, p) = seeded(openlens_flags::MAX_USERS);
    let a = read(&h, &p).await.unwrap();
    assert_eq!(a[0].treated, openlens_flags::MAX_USERS as i64);
    assert_eq!(a[0].treated_active, 1);
}

/// #1227: one read for every list, of more people than a query returns
/// rows, and of the daily tables for the days that are over.
#[tokio::test]
async fn the_lists_of_every_flag_are_read_at_once() {
    let (mut h, p) = TestHost::new();
    let keys = ["one", "two", "three"];
    let of = |key: &str| -> Vec<String> {
        (0..openlens_flags::MAX_USERS)
            .map(|n| format!("{key}-{n}"))
            .collect()
    };
    let mut ids = Vec::new();
    for key in keys {
        list(&h, &p, key, &of(key));
        // All but the first came: half of them five days ago, the others
        // just now.
        ids.extend(of(key).into_iter().skip(1));
    }
    assert!(ids.len() > Limits::default().max_rows);
    let days_ago = |n: usize| if n % 2 == 0 { 5 * 24 * 60 } else { 5 };
    let who = ids.iter().enumerate();
    visits(&h, &p, who.map(|(n, id)| (id.as_str(), days_ago(n))));
    for day in rollup::missing(h.data_dir(), &p.id, Utc::now()).unwrap() {
        let tables = h
            .query()
            .rollup_day(&p.id, &day.to_string(), None, &DayFeatures::default())
            .await
            .unwrap();
        assert!(rollup::write(h.data_dir(), &p.id, day, rollup::generation(), &tables).unwrap());
    }

    let reads = Reads::default();
    h.note_reads(&reads);
    let members = |role: &str| Filters {
        role: Some(role.into()),
        ..Filters::default()
    };
    let all = openlens_flags::MAX_USERS as i64;
    for (filters, active) in [
        (None, all - 1),
        (Some(members("member")), all - 1),
        (Some(members("admin")), 0),
    ] {
        let input = FlagAudiencesInput {
            project: p.id.clone(),
            filters,
        };
        let a = FlagAudiences::run(&h, &Caller::default(), input)
            .await
            .unwrap();
        assert_eq!(a.len(), keys.len());
        for flag in a {
            assert_eq!((flag.treated, flag.treated_active), (all, active));
        }
        let last = rollup::last_closed(Utc::now()).to_string();
        let reads = reads.take();
        let of_events: Vec<_> = reads.iter().filter(|r| !r.event_days.is_empty()).collect();
        assert_eq!(of_events.len(), 1, "{of_events:?}");
        assert!(of_events[0].event_days.iter().all(|d| *d > last));
        assert!(!of_events[0].sql.contains("one-1"), "no id in its text");
    }
}

#[tokio::test]
async fn a_count_that_fails_is_an_error_and_not_nobody() {
    let (mut h, p) = seeded(2);
    assert_eq!(read(&h, &p).await.unwrap()[0].treated_active, 1);
    h.fail_queries(&["SELECT DISTINCT distinct_id"]);
    assert!(matches!(read(&h, &p).await, Err(Error::Unavailable(_))));
    h.meta().lose_table_for_tests("flags").unwrap();
    assert!(matches!(read(&h, &p).await, Err(Error::Storage(_))));
}

#[tokio::test]
async fn the_live_page_lists_the_day_only_when_nobody_came() {
    let earlier = ev("ann", "$pageview", "s-ann", 60, "/home", "{}");
    let now = ev("bob", "$pageview", "s-bob", 2, "/home", "{}");
    let server = ev("$server", "$error", "s-server", 1, "/home", "{}");
    let who = |evs: Vec<Event>| async move {
        let (_dir, q) = store(&evs);
        let l = openlens_engine::live(&q, "p", None, &Filters::default())
            .await
            .unwrap();
        l.events
            .into_iter()
            .map(|e| e.distinct_id)
            .collect::<Vec<_>>()
    };
    // Someone is there: the list is of the last 30 minutes, as the rest of
    // the page.
    let busy = who(vec![earlier.clone(), now, server.clone()]).await;
    assert_eq!(busy, ["$server", "bob"]);
    // Nobody, the server aside: the page still says since when.
    assert_eq!(who(vec![earlier, server]).await, ["$server", "ann"]);
}
