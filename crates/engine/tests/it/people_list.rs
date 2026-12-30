//! The list of the people of a period: the same people as the shape of use,
//! page by page, from the daily tables, and nobody who cannot be followed
//! or whose account would name them.

use openlens_engine::churn::MAX_QUIET;
use openlens_engine::commands::people::{Beside, List, ListInput, beside};
use openlens_engine::commands::usage::{Shape, ShapeInput};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_engine::people_list::{Listed, PAGE, PeopleList, State};
use openlens_query::Reads;
use openlens_storage::rollup;

use super::anonymous_users::{USER, VISITOR, host as anonymous, id};
use super::churn_rollup::{drop_events, rolled_copy};
use super::lifecycle::{ev, store};
use super::users_rule::Mixed;
use super::*;

/// `who` active once on each of the days `days` ago, with the role `role`.
fn on(who: &str, days: &[i64], role: &str) -> Vec<Event> {
    days.iter()
        .map(|d| {
            let session = format!("s-{who}-{d}");
            let mut e = ev(who, "$click", &session, d * 24 * 60, "/", "{}");
            e.role = Some(role.into());
            e
        })
        .collect()
}

/// People in each state of a week, and of a month: `core` every day, `new`
/// and `late` for the first time, `back` after two weeks, `gone` last week.
fn planted() -> Vec<Event> {
    let every: Vec<i64> = (0..=40).collect();
    [
        on("core", &every, "member"),
        on("new", &[2, 5], "member"),
        on("late", &[2], "guest"),
        on("back", &[3, 20], "member"),
        on("gone", &[9, 12], "guest"),
        on("long-gone", &[33], "member"),
    ]
    .concat()
}

fn input() -> ListInput {
    ListInput {
        project: "p".into(),
        period: Some("week".into()),
        ..ListInput::default()
    }
}

async fn list(host: &Mixed, input: ListInput) -> PeopleList {
    List::run(host, &Caller::default(), input).await.unwrap()
}

fn ids(l: &PeopleList) -> Vec<&str> {
    l.people.iter().map(|p| p.id.as_str()).collect()
}

fn day(ago: i64) -> String {
    (Utc::now() - Duration::days(ago))
        .format("%Y-%m-%d")
        .to_string()
}

/// The totals and the states are those of `use.shape`, whatever the period
/// and the role.
#[tokio::test]
async fn the_totals_are_those_of_the_shape_of_use() {
    let (dir, q) = store(&planted());
    let host = Mixed::of(dir, q);
    for period in ["week", "month", "quarter"] {
        for role in [None, Some("guest"), Some("nobody")] {
            let filters = Filters {
                role: role.map(str::to_owned),
                ..Filters::default()
            };
            let asked = ShapeInput {
                project: "p".into(),
                filters: filters.clone(),
                feature: None,
                account: None,
                period: Some(period.into()),
            };
            let shape = Shape::run(&host, &Caller::default(), asked).await.unwrap();
            let (all, new, back, left) = shape
                .latest()
                .map_or((0, 0, 0, 0), |g| (g.active, g.new, g.back, g.left));
            for (state, total) in [("all", all), ("new", new), ("back", back), ("left", left)] {
                let l = list(
                    &host,
                    ListInput {
                        filters: filters.clone(),
                        period: Some(period.into()),
                        state: Some(state.into()),
                        ..input()
                    },
                )
                .await;
                let t = l.totals;
                let what = format!("{period} {role:?} {state}");
                assert_eq!(
                    (t.all, t.new, t.back, t.left),
                    (all, new, back, left),
                    "{what}"
                );
                assert_eq!(l.people.len() as i64, total, "{what}: {:?}", ids(&l));
            }
        }
    }
}

#[tokio::test]
async fn each_person_has_their_days_and_state_the_last_active_first() {
    let (dir, q) = store(&planted());
    let host = Mixed::of(dir, q);
    let l = list(&host, input()).await;
    assert_eq!(ids(&l), ["core", "late", "new", "back"]);
    assert_eq!((l.from.clone(), l.to.clone()), (day(7), day(1)));
    let one = |who: &str| -> Listed { l.people.iter().find(|p| p.id == who).unwrap().clone() };
    let core = one("core");
    assert_eq!((core.state, core.days.len()), (State::Stayed, 7));
    assert_eq!(core.last_day, day(0), "today is told, and in no period");
    assert_eq!(
        (one("new").state, one("new").days),
        (State::New, vec![day(5), day(2)])
    );
    assert_eq!(
        (one("back").state, one("back").days),
        (State::Back, vec![day(3)])
    );
    let asked = ListInput {
        state: Some("left".into()),
        ..input()
    };
    let left = list(&host, asked).await;
    assert_eq!(ids(&left), ["gone"]);
    assert!(left.people[0].days.is_empty() && left.people[0].last_day == day(9));
}

/// Two pages hold everybody once, also when all were last active the same
/// day.
#[tokio::test]
async fn the_pages_do_not_overlap() {
    let evs: Vec<Event> = (0..PAGE + 7)
        .flat_map(|i| on(&format!("p-{i:03}"), &[2], "member"))
        .collect();
    let (dir, q) = store(&evs);
    let host = Mixed::of(dir, q);
    let mut seen = Vec::new();
    for (page, more) in [(1, true), (2, false), (3, false)] {
        let asked = ListInput {
            page: Some(page),
            ..input()
        };
        let l = list(&host, asked).await;
        assert_eq!(l.more, more, "{page}");
        seen.extend(l.people.into_iter().map(|p| p.id));
    }
    let all: Vec<String> = (0..PAGE + 7).map(|i| format!("p-{i:03}")).collect();
    assert_eq!(seen, all);
    for (page, state, period) in [
        (0, "all", "week"),
        (201, "all", "week"),
        (1, "lost", "week"),
        (1, "all", "day"),
    ] {
        let asked = ListInput {
            page: Some(page),
            state: Some(state.into()),
            period: Some(period.into()),
            ..input()
        };
        let refused = List::run(&host, &Caller::default(), asked).await;
        assert!(
            matches!(refused, Err(Error::Invalid(_))),
            "{page} {state} {period}"
        );
    }
}

/// An account of two people would name them: it is not written, and a search
/// for it finds nobody by it.
#[tokio::test]
async fn a_small_account_is_neither_named_nor_found() {
    let who = [
        ("ann", "Acme"),
        ("bob", "Acme"),
        ("cid", "Acme"),
        ("dan", "Tiny"),
        ("eve", "Tiny"),
    ];
    let evs: Vec<Event> = who
        .iter()
        .flat_map(|(id, _)| on(id, &[2], "member"))
        .collect();
    let (dir, q) = store(&evs);
    let host = Mixed::of(dir, q);
    for (id, account) in who {
        host.meta()
            .identify("p", id, Some("member"), Some(account), None, Utc::now())
            .unwrap();
    }
    let l = list(&host, input()).await;
    for p in &l.people {
        let small = ["dan", "eve"].contains(&p.id.as_str());
        assert_eq!(p.small_account, small, "{p:?}");
        assert_eq!(p.account.as_deref(), (!small).then_some("Acme"), "{p:?}");
        assert_eq!(p.role.as_deref(), Some("member"));
    }
    for (search, found) in [
        ("acm", vec!["ann", "bob", "cid"]),
        ("ACME", vec!["ann", "bob", "cid"]),
        ("tiny", vec![]),
        ("Tin", vec![]),
        ("EV", vec!["eve"]),
        ("nn", vec![]),
        ("%", vec![]),
        ("' OR 1=1 --", vec![]),
    ] {
        let asked = ListInput {
            search: Some(search.into()),
            ..input()
        };
        let l = list(&host, asked).await;
        assert_eq!(ids(&l), found, "{search}");
        assert_eq!(l.totals.all, 5, "the totals do not follow the search");
    }
    let long = ListInput {
        search: Some("x".repeat(201)),
        ..input()
    };
    let refused = List::run(&host, &Caller::default(), long).await;
    assert!(matches!(refused, Err(Error::Invalid(_))));
}

/// The closed days come from their daily table, with the same list once
/// their events are gone.
#[tokio::test]
async fn the_list_reads_no_event_of_a_closed_day() {
    let (dir, q) = store(&planted());
    let before = list(&Mixed::of(dir, q.clone()), input()).await;
    // The files of the first host went with it.
    let (dir, _) = store(&planted());
    let (rolled, _) = rolled_copy(dir.path()).await;
    let reads = Reads::default();
    let q = QueryEngine::new(rolled.path(), Limits::default()).noting(&reads);
    let host = Mixed::of(rolled, q);
    assert_eq!(list(&host, input()).await, before);
    let last = rollup::last_closed(Utc::now()).to_string();
    let page: Vec<_> = reads
        .take()
        .into_iter()
        .filter(|r| r.sql.contains("AS earlier"))
        .collect();
    assert_eq!(page.len(), 1);
    let closed = page[0].event_days.iter().find(|d| **d <= last);
    assert_eq!(closed, None, "{}", page[0].sql);
    let (rolled, days) = rolled_copy(dir.path()).await;
    drop_events(rolled.path(), &days);
    let q = QueryEngine::new(rolled.path(), Limits::default());
    assert_eq!(list(&Mixed::of(rolled, q), input()).await, before);
}

/// The team is left out unless asked for.
#[tokio::test]
async fn the_team_is_listed_only_when_asked_for() {
    let mut evs = planted();
    evs.extend(on("dev", &[2], "member"));
    evs.push(ev(
        "dev",
        "$identify",
        "s-dev-2",
        2 * 24 * 60,
        "/",
        r#"{"$internal":true}"#,
    ));
    for who in ["core", "new", "late", "back", "gone", "long-gone"] {
        evs.push(ev(who, "$identify", "s-id", 41 * 24 * 60, "/", "{}"));
    }
    let (dir, q) = store(&evs);
    let host = Mixed::of(dir, q);
    assert!(!ids(&list(&host, input()).await).contains(&"dev"));
    let filters = Filters {
        internal: true,
        ..Filters::default()
    };
    let asked = ListInput { filters, ..input() };
    let l = list(&host, asked).await;
    assert!(ids(&l).contains(&"dev"));
    assert_eq!(l.totals.all, l.people.len() as i64);
}

/// Somebody measured anonymously has an id for one day: they are nobody to
/// find again.
#[tokio::test]
async fn nobody_anonymous_is_listed_nor_counted() {
    let mut evs = planted();
    for who in ["core", "new", "late", "back", "gone", "long-gone"] {
        evs.push(ev(who, "$identify", "s-id", 41 * 24 * 60, "/", "{}"));
    }
    for d in 1..6 {
        for n in 0..4 {
            evs.extend(on(&id(USER, d * 10 + n), &[d], "member"));
            evs.extend(on(&id(VISITOR, d * 10 + n), &[d], "member"));
        }
    }
    let host = anonymous(&evs).await;
    for state in ["all", "new", "back", "left"] {
        let asked = ListInput {
            state: Some(state.into()),
            ..input()
        };
        let l = list(&host, asked).await;
        assert!(
            l.people.iter().all(|p| !p.id.starts_with("ck")),
            "{:?}",
            ids(&l)
        );
        assert_eq!((l.totals.all, l.totals.left), (4, 1), "{state}");
    }
    let asked = ListInput {
        search: Some(USER.into()),
        ..input()
    };
    assert!(list(&host, asked).await.people.is_empty());
}

/// Beside the people another list chose: their days up to yesterday, the
/// account only when it has three known users, and nobody else.
#[tokio::test]
async fn the_days_and_the_account_of_chosen_people() {
    let (dir, q) = store(&planted());
    let host = Mixed::of(dir, q);
    for (id, account) in [
        ("core", "Acme"),
        ("new", "Acme"),
        ("late", "Acme"),
        ("gone", "Tiny"),
    ] {
        host.meta()
            .identify("p", id, Some("member"), Some(account), None, Utc::now())
            .unwrap();
    }
    let chosen = ["core", "gone", "back", "nobody"];
    let of = beside(&host, "p", &Filters::default(), &chosen, 28)
        .await
        .unwrap();
    assert_eq!(of.len(), 4);
    let core = &of["core"];
    assert_eq!((core.days.len(), core.days.last()), (28, Some(&day(1))));
    assert_eq!(core.account.as_deref(), Some("Acme"));
    let gone = Beside {
        days: vec![day(12), day(9)],
        account: None,
        small_account: true,
    };
    assert_eq!(of["gone"], gone);
    assert_eq!(of["back"].days, [day(20), day(3)]);
    assert_eq!(of["nobody"], Beside::default());
    // The longest list of quiet people is longer than a page of this one.
    let many: Vec<String> = (1..MAX_QUIET).map(|i| format!("nobody-{i}")).collect();
    let mut many: Vec<&str> = many.iter().map(String::as_str).collect();
    many.push("core");
    let of = beside(&host, "p", &Filters::default(), &many, 28)
        .await
        .unwrap();
    assert_eq!((of.len(), of["core"].days.len()), (MAX_QUIET, 28));
    assert_eq!(of["core"].account.as_deref(), Some("Acme"));
    let none = beside(&host, "p", &Filters::default(), &[], 28).await;
    assert!(none.unwrap().is_empty());
}
