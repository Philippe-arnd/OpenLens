//! Who is new, back and gone on the board (#1311): the accounting of the
//! shape of use, over the board's period and in the reader's days.

use chrono::Duration;
use openlens_engine::rhythm::Cadence;
use openlens_engine::use_shape::{self, Ask, Growth};
use openlens_engine::{Filters, Window, board};
use openlens_event::Event;
use openlens_query::{Limits, QueryEngine};

use super::anonymous_users::{USER, host, id};
use super::churn_rollup::rolled_copy;
use super::default_period::{ev, noon, on, store};
use super::lifecycle;

/// `who` on each of the days `days` ago, identified the first time.
fn came(who: &str, days: &[i64], identify: &str) -> Vec<Event> {
    let mut out = vec![ev(who, "$identify", noon(days[0]), identify)];
    out.extend(days.iter().map(|d| ev(who, "$pageview", noon(*d), "{}")));
    out
}

fn counts(g: &Growth) -> [i64; 6] {
    [g.active, g.before, g.new, g.back, g.stayed, g.left]
}

/// One person of each kind, and one whose account is older than their first
/// visit here: they are back, not new.
fn people() -> Vec<Event> {
    let created = format!(
        r#"{{"$created_at":"{}"}}"#,
        noon(200).format("%Y-%m-%dT%H:%M:%SZ")
    );
    [
        came("stays", &[40, 10], "{}"),
        came("left", &[35], "{}"),
        came("back", &[70, 5], "{}"),
        came("known", &[4], &created),
        came("new", &[6], "{}"),
        vec![ev("visitor", "$pageview", noon(3), "{}")],
    ]
    .concat()
}

#[tokio::test]
async fn it_adds_up_and_is_that_of_the_shape_of_use() {
    let (dir, q) = store(&people());
    let (rolled, _) = rolled_copy(dir.path()).await;
    let from_tables = QueryEngine::new(rolled.path(), Limits::default());
    for q in [&q, &from_tables] {
        let f = on(Window::DEFAULT_PAGE);
        let b = board(q, "p", &f, None).await.unwrap();
        let m = b.movement.as_ref().unwrap();
        assert_eq!(counts(&m.people), [4, 2, 1, 2, 1, 1], "{m:?}");
        assert!(m.note.is_none());
        let ask = Ask {
            period: Some(Cadence::Weekly),
            ..Ask::default()
        };
        let shape = use_shape::read(q, "p", None, &f, ask).await.unwrap();
        assert_eq!(shape.unwrap().latest(), Some(&m.people));
    }
}

/// People on both sides of the midnights where the periods end, in three
/// zones: the totals are those of the board's own numbers.
#[tokio::test]
async fn its_totals_are_the_people_of_the_board() {
    let mut evs = people();
    for (i, hours) in [-13, -9, -3, 4, 9, 13].into_iter().enumerate() {
        for (j, days) in [1, 28, 56].into_iter().enumerate() {
            let at = noon(days) + Duration::hours(hours);
            let who = format!("edge-{i}-{j}");
            evs.push(ev(&who, "$identify", at, "{}"));
            evs.push(ev(&who, "$pageview", at, "{}"));
        }
    }
    let (dir, q) = store(&evs);
    let (rolled, _) = rolled_copy(dir.path()).await;
    let from_tables = QueryEngine::new(rolled.path(), Limits::default());
    for q in [&q, &from_tables] {
        for tz in ["UTC", "Asia/Tokyo", "America/Los_Angeles"] {
            for window in [
                Window::DEFAULT_PAGE,
                Window::Whole { days: 7 },
                Window::Rolling,
            ] {
                let f = Filters {
                    tz: tz.into(),
                    ..on(window)
                };
                let b = board(q, "p", &f, None).await.unwrap();
                let (w, m) = (b.window.as_ref().unwrap(), b.movement.as_ref().unwrap());
                let g = &m.people;
                let before = w.previous.as_ref().unwrap().users;
                assert_eq!((g.active, g.before), (w.current.users, before), "{f:?}");
                assert_eq!(g.before + g.new + g.back - g.left, g.active, "{f:?}");
            }
        }
    }
}

#[tokio::test]
async fn nothing_is_said_without_a_period_before() {
    let (_d, q) = store(&came("ann", &[20, 3], "{}"));
    let b = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    assert!(b.window.is_some());
    let json = b.json();
    assert!(json.get("movement").is_none(), "absent, not zero: {json}");
    let fixed = board(&q, "p", &Filters::default(), None).await.unwrap();
    assert!(fixed.movement.is_none(), "no window, no movement");
}

/// Nobody is identified: an earlier day tells who came back.
#[tokio::test]
async fn an_app_without_accounts_knows_who_came_back() {
    let (_d, q) = store(&[
        ev("old", "$pageview", noon(80), "{}"),
        ev("old", "$pageview", noon(3), "{}"),
        ev("fresh", "$pageview", noon(3), "{}"),
    ]);
    let b = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    let g = &b.movement.as_ref().unwrap().people;
    assert_eq!((g.new, g.back, g.active), (1, 1, 2), "{g:?}");
}

/// Somebody anonymous has another id every day: only the people measured in
/// detail are followed, and it is said (D-322).
#[tokio::test]
async fn anonymous_people_are_in_no_total_and_it_is_said() {
    let mut evs = Vec::new();
    for day in 0..10_i64 {
        for n in 0..4 {
            let who = id(USER, day * 10 + n);
            let session = format!("s-{who}");
            evs.push(lifecycle::ev(
                &who,
                "$pageview",
                &session,
                day * 1_440,
                "/",
                "{}",
            ));
        }
    }
    for day in [6, 2] {
        let session = format!("ann-{day}");
        evs.push(lifecycle::ev(
            "ann",
            "$identify",
            &session,
            day * 1_440,
            "/",
            "{}",
        ));
    }
    let host = host(&evs).await;
    let b = board(&host.query, "p", &on(Window::Whole { days: 4 }), None)
        .await
        .unwrap();
    let m = b.movement.as_ref().unwrap();
    assert_eq!(counts(&m.people), [1, 1, 0, 0, 1, 0], "{m:?}");
    assert!(m.note.is_some());
    assert!(b.window.as_ref().unwrap().current.users > m.people.active);
}
