//! Who counts as a user, on every surface (#1170, D-150, D-191): an
//! identified person; every visitor while nobody outside the team was
//! identified; never the team nor `$server`.

use openlens_engine::{Filters, board, goals};
use openlens_event::Event;
use openlens_featuremap::{FeatureMap, parse};

use super::lifecycle::{ev, store};

/// The feature every kind of person uses, and one nobody uses.
fn map() -> FeatureMap {
    parse(
        "roles:\n  - key: member\n    match: [member]\n\
         features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    success: search_done\n\
         \x20 - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
    )
    .map
    .unwrap()
}

/// How many people of a kind came, used *search* and reached its success.
#[derive(Clone, Copy)]
struct Kind {
    came: usize,
    used: usize,
    done: usize,
}

/// The events of `n` people named `name-0`, `name-1`…, one session each.
fn people(name: &str, n: Kind, identify: Option<&str>) -> Vec<Event> {
    let mut evs = Vec::new();
    for i in 0..n.came {
        let (who, s) = (format!("{name}-{i}"), format!("s-{name}-{i}"));
        evs.push(ev(&who, "$pageview", &s, 90, "/", "{}"));
        if let Some(props) = identify {
            evs.push(ev(&who, "$identify", &s, 89, "/", props));
        }
        if i < n.used {
            evs.push(ev(&who, "$click", &s, 80, "/search", "{}"));
        }
        if i < n.done {
            evs.push(ev(&who, "search_done", &s, 79, "/search", "{}"));
        }
    }
    for e in &mut evs {
        e.role = Some("member".into());
    }
    evs
}

/// Everyone who can be mistaken for a user (#1170): identified users, the
/// last of whom started logged out (a linked anonymous id), anonymous
/// visitors, two people of the team, and the `$server` pseudo user.
fn mixed(users: Kind, visitors: Kind) -> Vec<Event> {
    let mut evs = people("user", users, Some("{}"));
    let last = format!("user-{}", users.came - 1);
    let s = format!("s-{last}");
    evs.push(ev("linked", "$pageview", &s, 95, "/", "{}"));
    let link = r#"{"$anon_distinct_id":"linked"}"#;
    evs.push(ev(&last, "$identify", &s, 88, "/", link));
    evs.extend(people("anon", visitors, None));
    let team = Kind {
        came: 2,
        used: 2,
        done: 2,
    };
    evs.extend(people("team", team, Some(r#"{"$internal":true}"#)));
    for (event, path) in [("$error", "/search"), ("search_done", "/search")] {
        let mut e = ev("$server", event, "s-server", 70, path, "{}");
        e.role = Some("member".into());
        evs.push(e);
    }
    evs
}

/// What `openlens-cli verify` sends to check the linkage (#711): a visit
/// and an `$identify` of a test person of the team, in `development`.
fn verify_run() -> Vec<Event> {
    let mut page = ev("verify-anon", "$pageview", "s-verify", 6, "/", "{}");
    let mut who = ev(
        "verify-person",
        "$identify",
        "s-verify",
        5,
        "/",
        r#"{"$anon_distinct_id":"verify-anon","$internal":true}"#,
    );
    page.environment = "development".into();
    who.environment = "development".into();
    vec![page, who]
}

/// #1163: an app without login keeps its visitors as users after
/// `openlens-cli verify` (or any team member) was identified; the first
/// identified person outside the team ends that.
#[tokio::test]
async fn a_team_member_does_not_end_the_count_of_visitors_as_users() {
    let mut evs: Vec<Event> = (0..5)
        .map(|i| {
            ev(
                &format!("anon-{i}"),
                "$pageview",
                &format!("s-{i}"),
                30,
                "/",
                "{}",
            )
        })
        .collect();
    let users = |evs: Vec<Event>| async move {
        let (_dir, q) = store(&evs);
        let b = board(&q, "p", &Filters::default(), None).await.unwrap();
        (b.users.mau, b.users.known, b.users.anonymous)
    };
    let before = users(evs.clone()).await;
    assert_eq!(before, (5, 5, 0), "nobody identified: visitors are users");
    evs.extend(verify_run());
    assert_eq!(users(evs.clone()).await, before, "the team ends nothing");
    evs.push(ev("alice", "$identify", "s-alice", 20, "/", "{}"));
    assert_eq!(
        users(evs).await,
        (1, 1, 5),
        "one identified person: only identified people are users"
    );
}

/// #1165: the board divides the feature's users by the active users, as the
/// goal does; visitors are in neither, and their uses still count.
#[tokio::test]
async fn board_adoption_is_the_share_of_users_and_equals_the_goal() {
    let (users, visitors) = (
        Kind {
            came: 10,
            used: 4,
            done: 2,
        },
        Kind {
            came: 16,
            used: 12,
            done: 9,
        },
    );
    let m = map();
    let f = Filters::default();
    let (_dir, q) = store(&mixed(users, visitors));
    let b = board(&q, "p", &f, Some((&m, 1))).await.unwrap();
    let search = b.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!(b.users.mau, 10);
    assert_eq!((search.users, search.completed_users), (4, 2), "{search:?}");
    // One day each, two when the test runs over midnight.
    assert!(search.user_days <= 2 * search.users, "{search:?}");
    assert!(
        search.uses > 16 && search.completed > 11,
        "actions count on all traffic: {search:?}"
    );
    let member = |list: &[openlens_engine::RoleUsers]| {
        list.iter()
            .find(|r| r.role.as_deref() == Some("member"))
            .map(|r| r.users)
    };
    assert_eq!(member(&b.roles), Some(10));
    assert_eq!(
        b.role_features,
        vec![("member".to_owned(), "search".to_owned(), 4)]
    );
    let matrix = openlens_engine::role_matrix(&q, "p", &m, Some(1), &f)
        .await
        .unwrap();
    assert_eq!(member(&matrix.roles), Some(10));
    assert_eq!(matrix.cells, b.role_features);
    let curve = b
        .curves
        .as_ref()
        .and_then(|c| c.features.iter().find(|x| x.key == "search"))
        .unwrap();
    assert_eq!((curve.now, curve.before), (4, 0), "{curve:?}");
    let weeks = goals::weekly(&q, "p", Some(&m), &f).await.unwrap();
    let goal = weeks.adoption_now.get("search").copied().unwrap();
    let shown = search.users as f64 / b.users.mau as f64;
    assert!((goal - shown).abs() < 1e-9, "goal {goal}, board {shown}");
}

/// #1165: while nobody was identified, every visitor is a user of the
/// feature, the server is not.
#[tokio::test]
async fn an_app_without_login_keeps_its_visitors_in_adoption() {
    let visitors = Kind {
        came: 6,
        used: 3,
        done: 1,
    };
    let mut evs = people("anon", visitors, None);
    evs.push(ev(
        "$server",
        "search_done",
        "s-server",
        70,
        "/search",
        "{}",
    ));
    let m = map();
    let (_dir, q) = store(&evs);
    let b = board(&q, "p", &Filters::default(), Some((&m, 1)))
        .await
        .unwrap();
    let search = b.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!(b.users.mau, 6);
    assert_eq!((search.users, search.completed_users), (3, 1), "{search:?}");
}

/// #1166: users back after a gap are users, on the board and on the Churn
/// page: a visitor who comes back counts only while nobody was identified.
#[tokio::test]
async fn a_visitor_who_comes_back_is_not_a_user_back_after_a_gap() {
    let back = |who: &str| {
        let day = 24 * 60;
        [
            ev(who, "$pageview", &format!("old-{who}"), 40 * day, "/", "{}"),
            ev(who, "$pageview", &format!("new-{who}"), 60, "/", "{}"),
        ]
    };
    let counts = |evs: Vec<Event>| async move {
        let (_dir, q) = store(&evs);
        let f = Filters::default();
        let b = board(&q, "p", &f, None).await.unwrap();
        let c = openlens_engine::churn(&q, "p", None, &f).await.unwrap();
        (b.users.resurrected, c.resurrected)
    };
    let mut evs: Vec<Event> = ["anon-1", "anon-2", "anon-3"]
        .into_iter()
        .flat_map(back)
        .collect();
    assert_eq!(counts(evs.clone()).await, (3, 3), "nobody identified");
    evs.extend(back("alice"));
    evs.push(ev("alice", "$identify", "new-alice", 59, "/", "{}"));
    assert_eq!(counts(evs).await, (1, 1), "alice only");
}
