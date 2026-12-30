//! `errors.list`: the groups of a period with their true first day, what was
//! seen since the newest release, and the share of the sessions with an
//! error, read from the daily tables.

use openlens_engine::commands::errors::{List, ListInput};
use openlens_engine::commands::{Caller, Command, Error};
use openlens_engine::errors::list::{Ask, ErrorList, ListedError, read};
use openlens_engine::rollups::day_features;
use openlens_query::Reads;
use openlens_storage::rollup;

use super::users_rule::Mixed;
use super::*;

const DAY: i64 = 24 * 60;

/// An error `message` of `user`, `mins_ago`, in the release `release`.
fn error(user: &str, session: &str, message: &str, mins_ago: i64, release: &str) -> Event {
    let props = serde_json::json!({"$message": message, "$source": "https://app.test/a.js:1:2"});
    let e = E {
        user,
        role: "member",
        session,
        event: "$error",
        mins_ago,
        feature: None,
        release,
        props: &props.to_string(),
    };
    Event {
        uuid: format!("{user}-{session}-{message}-{mins_ago}"),
        ..mk(&e, 0)
    }
}

fn visit(user: &str, session: &str, mins_ago: i64, release: &str) -> Event {
    let e = E {
        user,
        role: "member",
        session,
        event: "$pageview",
        mins_ago,
        feature: None,
        release,
        props: "{}",
    };
    mk(&e, 0)
}

fn store(evs: &[Event]) -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

async fn listed(evs: &[Event]) -> ErrorList {
    let (_dir, q) = store(evs);
    let out = read(&q, "p", None, &Filters::default(), Ask::default()).await;
    let out = out.unwrap();
    assert!(out.unread.is_empty(), "{:?}", out.unread);
    out
}

fn group<'a>(list: &'a ErrorList, message: &str) -> &'a ListedError {
    let of = |g: &&ListedError| g.group.sample == message;
    list.groups.iter().find(of).unwrap()
}

#[tokio::test]
async fn an_error_is_seen_since_the_newest_release_only_after_its_first_event() {
    let mut evs = vec![
        error("ann", "s1", "boom", 5 * DAY, "v1"),
        visit("ann", "s2", 2 * DAY, "v2"),
        visit("bob", "s3", DAY, "v2"),
    ];
    let list = listed(&evs).await;
    let newest = list.newest_release.as_ref().unwrap();
    assert_eq!((newest.release.as_str(), newest.sessions), ("v2", 2));
    assert_eq!(group(&list, "boom").seen_since_release, Some(false));

    // Still in the old release, by somebody who did not reload the page.
    evs.push(error("ann", "s4", "boom", 60, "v1"));
    let list = listed(&evs).await;
    assert_eq!(group(&list, "boom").seen_since_release, Some(true));

    for e in &mut evs {
        e.release = None;
    }
    let list = listed(&evs).await;
    assert!(list.newest_release.is_none());
    assert_eq!(group(&list, "boom").seen_since_release, None);
}

#[tokio::test]
async fn the_first_time_of_an_error_is_looked_for_before_the_period() {
    let first = error("ann", "s1", "older", 60 * DAY, "v1");
    let day = first.timestamp.format("%Y-%m-%d").to_string();
    let evs = [
        first,
        error("ann", "s2", "older", 60, "v2"),
        // On the first of the 90 days read: it may be older than that.
        error("ann", "s3", "oldest", 90 * DAY - 60, "v1"),
        error("ann", "s4", "oldest", 60, "v2"),
        // Not seen in the period.
        error("ann", "s5", "gone", 60 * DAY, "v1"),
    ];
    let list = listed(&evs).await;
    assert_eq!(list.groups.len(), 2);
    let older = group(&list, "older");
    assert!(older.group.first_seen.starts_with(&day), "{older:?}");
    assert_eq!(older.group.count, 1, "the counts stay those of the period");
    assert!(!older.first_seen_before && group(&list, "oldest").first_seen_before);
}

/// The sessions of the closed days come from their daily table, whatever the
/// map they were rolled up with, and give the numbers of the events.
#[tokio::test]
async fn the_sessions_with_an_error_read_no_event_of_a_closed_day() {
    let last = rollup::last_closed(Utc::now());
    let mut evs = Vec::new();
    for ago in [0, 5, 20, 30, 45, 60] {
        let noon = (last - Duration::days(ago)).and_hms_opt(12, 0, 0).unwrap();
        let mins = (Utc::now() - noon.and_utc()).num_minutes();
        for n in 0..3 {
            let (user, session) = (format!("u{n}"), format!("s{n}-{ago}"));
            evs.push(visit(&user, &session, mins, "v1"));
        }
        evs.push(error("u0", &format!("s0-{ago}"), "boom", mins, "v1"));
    }
    let (dir, q) = store(&evs);
    let f = Filters {
        window: openlens_engine::Window::DEFAULT_PAGE,
        ..Filters::default()
    };
    let ask = Ask::default();
    let before = read(&q, "p", None, &f, ask).await.unwrap().sessions;

    let map = parse(
        "roles:\n  - key: staff\n    match: [member]\nfeatures:\n  - key: a\n    name: A\n    entry: { routes: ['/a'] }\n",
    );
    let features = day_features(Some((&map.map.unwrap(), 1)));
    for d in rollup::missing(dir.path(), "p", Utc::now()).unwrap() {
        let tables = q.rollup_day("p", &d.to_string(), None, &features).await;
        let erased = rollup::erasures(dir.path(), "p");
        assert!(rollup::write(dir.path(), "p", d, erased, &tables.unwrap()).unwrap());
    }
    let reads = Reads::default();
    let q = QueryEngine::new(dir.path(), Limits::default()).noting(&reads);
    let after = read(&q, "p", None, &f, ask).await.unwrap().sessions;
    assert_eq!(after, before);
    let after = after.unwrap();
    assert_eq!((after.period.sessions, after.period.errored), (9, 3));
    let previous = after.previous.unwrap();
    assert_eq!((previous.sessions, previous.errored), (6, 2));
    let daily: Vec<_> = reads
        .take()
        .into_iter()
        .filter(|r| r.sql.contains("AS errored"))
        .collect();
    assert!(!daily.is_empty());
    for r in daily {
        let closed = r.event_days.iter().find(|d| **d <= last.to_string());
        assert_eq!(closed, None, "{}", r.sql);
    }
}

#[tokio::test]
async fn the_groups_follow_the_order_asked_for_and_are_all_counted() {
    let letters: Vec<String> = ('a'..='v').map(|c| format!("only {c}")).collect();
    let mut evs: Vec<Event> = letters
        .iter()
        .map(|m| error("zoe", "s-zoe", m, 90, "v1"))
        .collect();
    for n in 0..3 {
        evs.push(error(
            &format!("u{n}"),
            &format!("a{n}"),
            "many people",
            60,
            "v1",
        ));
    }
    for n in 0..5 {
        evs.push(error("ann", &format!("b{n}"), "many sessions", 60, "v1"));
    }
    let (dir, q) = store(&evs);
    let host = Mixed::of(dir, q);
    let run = |sort: Option<&str>| {
        let input = ListInput {
            project: "p".into(),
            sort: sort.map(Into::into),
            ..ListInput::default()
        };
        let host = &host;
        async move { List::run(host, &Caller::default(), input).await }
    };
    for (sort, first) in [
        (None, "many people"),
        (Some("users"), "many people"),
        (Some("sessions"), "many sessions"),
    ] {
        let list = run(sort).await.unwrap();
        assert_eq!(list.groups[0].group.sample, first, "{sort:?}");
        assert_eq!(list.groups.len(), 20);
        assert_eq!(list.groups_total, Some(letters.len() as i64 + 2));
    }
    assert!(matches!(run(Some("worst")).await, Err(Error::Invalid(_))));
}

/// The groups are those of the whole days (D-373), and one that came back
/// today is seen since the release of today.
#[tokio::test]
async fn an_error_of_today_is_not_in_the_period_and_counts_since_the_release() {
    let midnight = Utc::now().date_naive().and_time(chrono::NaiveTime::MIN);
    let at = |mut e: Event, ago: i64, micros: i64| {
        let noon = Duration::days(ago) - Duration::hours(12);
        let t = midnight.and_utc() + Duration::microseconds(micros);
        e.timestamp = if ago == 0 { t } else { t - noon };
        e.received_at = e.timestamp;
        e
    };
    let evs = [
        at(visit("ann", "s0", 7, "v1"), 60, 0),
        at(error("ann", "s1", "boom", 1, "v1"), 5, 0),
        at(error("ann", "s2", "still", 2, "v1"), 5, 1),
        at(visit("bob", "s3", 3, "v2"), 0, 1),
        at(error("bob", "s3", "boom", 4, "v2"), 0, 2),
        at(error("bob", "s3", "of today", 5, "v2"), 0, 3),
    ];
    let (_dir, q) = store(&evs);
    let f = Filters {
        window: openlens_engine::Window::DEFAULT_PAGE,
        ..Filters::default()
    };
    let list = read(&q, "p", None, &f, Ask::default()).await.unwrap();
    assert!(list.unread.is_empty(), "{:?}", list.unread);
    assert_eq!(list.groups.len(), 2, "not the one of today");
    let boom = group(&list, "boom");
    assert_eq!((boom.group.count, boom.seen_since_release), (1, Some(true)));
    assert_eq!(group(&list, "still").seen_since_release, Some(false));
    let days = boom.days.clone().unwrap();
    let sessions = list.sessions.unwrap();
    // Five days ago, when the last point is yesterday.
    assert_eq!(days.len(), sessions.series.len());
    assert_eq!((days.iter().sum::<i64>(), days[days.len() - 5]), (1, 1));
    assert_eq!((sessions.period.sessions, sessions.period.errored), (2, 2));
    let today = sessions.today.unwrap();
    assert_eq!((today.sessions, today.errored), (1, 1));
    assert_eq!(list.period.to, sessions.period.to);
}

/// A session with the same error before and after midnight is one session of
/// that error, by the day and by the week.
#[tokio::test]
async fn a_session_over_midnight_counts_once() {
    let today = Utc::now().date_naive();
    let midnight = (today - Duration::days(9)).and_time(chrono::NaiveTime::MIN);
    let at = |mut e: Event, mins: i64| {
        e.timestamp = midnight.and_utc() + Duration::minutes(mins);
        e.received_at = e.timestamp;
        e
    };
    let evs = [
        at(error("ann", "s1", "boom", 1, "v1"), -10),
        at(error("ann", "s1", "boom", 2, "v1"), 10),
        at(error("bob", "s2", "boom", 3, "v1"), 20),
        // The data go back to before the longer period.
        at(visit("ann", "s0", 4, "v1"), -120 * DAY),
    ];
    let (_dir, q) = store(&evs);
    for (n, week) in [(28, false), (90, true)] {
        let f = Filters {
            window: openlens_engine::Window::Range {
                from: today - Duration::days(n),
                to: today - Duration::days(1),
            },
            ..Filters::default()
        };
        let list = read(&q, "p", None, &f, Ask::default()).await.unwrap();
        assert!(list.unread.is_empty(), "{:?}", list.unread);
        let boom = group(&list, "boom");
        let days = boom.days.clone().unwrap();
        let series = &list.sessions.as_ref().unwrap().series;
        assert_eq!(series.iter().any(|p| p.from != p.to), week, "{n}");
        assert_eq!((boom.group.sessions, days.iter().sum::<i64>()), (2, 2));
        let errored: Vec<i64> = series.iter().map(|p| p.errored).collect();
        assert_eq!(errored, days, "the error is the only one: {n} days");
    }
}
