//! The most frequent errors of the board's period (#1313).

use openlens_engine::{Filters, FullBoard, Window, board};
use openlens_event::Event;
use openlens_query::{Limits, QueryEngine};

use super::churn_rollup::rolled_copy;
use super::default_period::{ev, noon, on, store};

/// `event` in `release`, `days` ago, in a session of its own.
fn at(event: &str, n: usize, release: &str, days: i64, message: &str) -> Event {
    let who = format!("{release}-{days}-{n}-{message}");
    let properties = format!(r#"{{"$message":"{message}"}}"#);
    let mut e = ev(&who, event, noon(days), &properties);
    e.release = Some(release.into());
    e
}

/// Three releases with traffic, and four errors with 4, 3, 2 and 1 sessions
/// in the last 28 days.
fn events() -> Vec<Event> {
    let mut evs = Vec::new();
    for (release, days) in [("v1", 80), ("v1", 40), ("v2", 20), ("v3", 5)] {
        evs.push(at("$pageview", 0, release, days, ""));
    }
    for (message, release, days, sessions) in [
        ("everywhere", "v1", 60, 1),
        ("everywhere", "v2", 19, 2),
        ("everywhere", "v3", 4, 2),
        ("gone", "v1", 50, 5),
        ("gone", "v2", 18, 3),
        ("fresh", "v3", 3, 2),
        ("rare", "v3", 3, 1),
    ] {
        evs.extend((0..sessions).map(|n| at("$error", n, release, days, message)));
    }
    evs
}

/// The errors named: their message, sessions and fact.
fn named(b: &FullBoard) -> Vec<(String, i64, String)> {
    let all = &b.top_errors.as_ref().unwrap().groups;
    all.iter()
        .map(|g| {
            let fact = g.fact.as_ref().map(|f| f.words()).unwrap_or_default();
            (g.message.clone(), g.sessions, fact)
        })
        .collect()
}

fn row(message: &str, sessions: i64, fact: &str) -> (String, i64, String) {
    (message.into(), sessions, fact.into())
}

#[tokio::test]
async fn the_three_errors_with_the_most_sessions_say_when_they_came() {
    let (dir, q) = store(&events());
    let (rolled, _) = rolled_copy(dir.path()).await;
    let from_tables = QueryEngine::new(rolled.path(), Limits::default());
    let last = format!("Last seen on {}", noon(18).date_naive());
    for q in [&q, &from_tables] {
        let b = board(q, "p", &on(Window::DEFAULT_PAGE), None)
            .await
            .unwrap();
        assert_eq!(
            named(&b),
            [
                row("everywhere", 4, "Since v1"),
                row("gone", 3, &last),
                row("fresh", 2, "New in v3"),
            ]
        );
        let top = b.top_errors.as_ref().unwrap();
        assert_eq!(top.sessions, 10, "the fourth one counts here");
        assert!(top.groups.iter().all(|g| g.sessions <= top.sessions));
        assert!(top.groups.iter().all(|g| g.place == "search"));
    }
}

/// A release filter names the errors of that release, and what is said of
/// them stays true of the environment.
#[tokio::test]
async fn a_filter_changes_the_errors_and_not_what_is_said_of_them() {
    let (_d, q) = store(&events());
    let f = Filters {
        release: Some("v3".into()),
        ..on(Window::DEFAULT_PAGE)
    };
    let b = board(&q, "p", &f, None).await.unwrap();
    assert!(named(&b).contains(&row("fresh", 2, "New in v3")));
    assert!(named(&b).contains(&row("everywhere", 2, "Since v1")));
}

/// v3 has no traffic yet: an error of v2 is not gone.
#[tokio::test]
async fn a_release_without_traffic_makes_no_error_the_last_one() {
    let mut evs = events();
    evs.retain(|e| e.release.as_deref() != Some("v3"));
    let (_d, q) = store(&evs);
    let b = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    assert_eq!(
        named(&b),
        [row("gone", 3, "Since v1"), row("everywhere", 2, "Since v1")]
    );
}

/// The app is older than what is read: the first release seen may not be
/// the first one with the error.
#[tokio::test]
async fn an_error_older_than_what_is_read_names_no_release() {
    let mut evs = events();
    evs.push(at("$pageview", 0, "v1", 100, ""));
    let (_d, q) = store(&evs);
    let b = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    let before = format!("Since before {}", noon(90).date_naive());
    assert_eq!(named(&b)[0], row("everywhere", 4, &before));
    assert_eq!(named(&b)[2], row("fresh", 2, "New in v3"));

    let fixed = board(&q, "p", &Filters::default(), None).await.unwrap();
    assert!(fixed.top_errors.is_none(), "no period, no list");
}
