//! From a visit to a habit, for the whole project, and the names behind a
//! channel (#1354), on small datasets counted by hand.

use openlens_engine::{AcquisitionReport, Touch, acquisition_report};
use openlens_event::Event;

use super::anonymous_users::{USER, VISITOR, host, id};
use super::lifecycle::{ev, store};
use super::*;

const DAY: i64 = 24 * 60;

/// `who` lands on `path` from `host`, `mins_ago`.
fn lands(who: &str, mins_ago: i64, path: &str, host: &str) -> Event {
    let props = format!(r#"{{"$channel":"search","$ref_host":"{host}"}}"#);
    ev(
        who,
        "$pageview",
        &format!("s-{who}"),
        mins_ago,
        path,
        &props,
    )
}

fn identified(who: &str, mins_ago: i64, props: &str) -> Event {
    let session = format!("s-{who}");
    ev(who, "$identify", &session, mins_ago, "/", props)
}

async fn report(q: &QueryEngine, by: &str) -> AcquisitionReport {
    let map = parse("features:\n  - key: orders\n    name: Orders\n    success: saved\n")
        .map
        .unwrap();
    acquisition_report(q, "p", Some(&map), &Filters::default(), by, Touch::First)
        .await
        .unwrap()
}

/// Three accounts created, one of them without a landing, a person who signed
/// up a year ago, and three visitors.
fn people() -> Vec<Event> {
    let year_ago = (Utc::now() - Duration::days(365)).to_rfc3339();
    let created = format!(r#"{{"$created_at":"{year_ago}"}}"#);
    vec![
        // Signed up before the period, and back in it with a success.
        lands("old", DAY + 9, "/", "search.test"),
        identified("old", DAY + 8, &created),
        ev("old", "saved", "s-old", 7, "/", "{}"),
        // Signed up, succeeded and came back.
        lands("new", DAY + 9, "/pricing", "search.test"),
        identified("new", DAY + 8, "{}"),
        ev("new", "saved", "s-new", 7, "/", "{}"),
        // Signed up, and that is all.
        lands("once", 9, "/pricing", "search.test"),
        identified("once", 8, "{}"),
        // Signed up in an app that sent no landing.
        identified("app", 8, "{}"),
        lands("v1", 6, "/", "search.test"),
        lands("v2", 6, "/", "search.test"),
        lands("v3", 6, "/", "rare.test"),
    ]
}

#[tokio::test]
async fn the_steps_count_the_accounts_created_with_or_without_a_landing() {
    let (_dir, q) = store(&people());
    let got = report(&q, "channel").await;
    let s = &got.steps;
    assert_eq!((s.visitors, s.accounts), (3, 3), "{s:?}");
    assert!((s.signup_rate - 0.5).abs() < 1e-9, "{s:?}");
    // The one who signed up a year ago did both, and is in neither.
    assert_eq!((s.first_success, s.came_back), (1, 1), "{s:?}");
    assert_eq!(s.accounts_without_landing, 1, "{s:?}");
    // The row holds that person, and not the account without a landing.
    let [row] = got.rows.as_slice() else {
        panic!("one channel: {:?}", got.rows);
    };
    assert_eq!((row.users, row.visitors, row.signed_up), (3, 3, 2));
    assert_eq!((row.reached, row.returned), (2, 2));
}

#[tokio::test]
async fn the_steps_do_not_depend_on_what_the_rows_are_grouped_by() {
    let (_dir, q) = store(&people());
    let steps = report(&q, "channel").await.steps;
    for by in ["source", "campaign", "referrer", "page"] {
        assert_eq!(report(&q, by).await.steps, steps, "{by}");
    }
}

/// A site that one person came from could point to that person.
#[tokio::test]
async fn a_name_behind_a_channel_shows_from_three_people() {
    let (_dir, q) = store(&people());
    let got = report(&q, "channel").await;
    let row = &got.rows[0];
    let names: Vec<_> = (row.names.iter())
        .map(|n| (n.kind.as_str(), n.name.as_str(), n.people))
        .collect();
    assert_eq!(names, [("host", "search.test", 5)]);
    assert_eq!(row.others, 1, "the one from the rare site: {row:?}");
    let told = serde_json::to_string(&got).unwrap();
    assert!(!told.contains("rare.test"), "{told}");
}

#[tokio::test]
async fn a_campaign_names_a_landing_before_its_site_and_three_names_show() {
    let mut evs = Vec::new();
    let props = r#"{"$channel":"paid","$utm_campaign":"spring","$ref_host":"news.test"}"#;
    for i in 0..4 {
        let who = format!("c{i}");
        evs.push(ev(&who, "$pageview", &format!("s-{who}"), 5, "/", props));
    }
    for site in ["a.test", "b.test", "c.test"] {
        for i in 0..3 {
            let who = format!("{site}-{i}");
            let props = format!(r#"{{"$channel":"paid","$ref_host":"{site}"}}"#);
            evs.push(ev(&who, "$pageview", &format!("s-{who}"), 5, "/", &props));
        }
    }
    let (_dir, q) = store(&evs);
    let got = report(&q, "channel").await;
    let row = &got.rows[0];
    let names: Vec<_> = (row.names.iter())
        .map(|n| (n.kind.as_str(), n.name.as_str(), n.people))
        .collect();
    let want = [
        ("campaign", "spring", 4),
        ("host", "a.test", 3),
        ("host", "b.test", 3),
    ];
    assert_eq!(names, want);
    // An app that identifies nobody: everyone is a user.
    assert_eq!((row.users, row.others), (13, 3), "{row:?}");
}

#[tokio::test]
async fn the_first_page_is_the_path_landed_on() {
    let (_dir, q) = store(&people());
    let got = report(&q, "page").await;
    let mut rows: Vec<_> = (got.rows.iter())
        .map(|r| (r.value.as_str(), r.users, r.visitors, r.signed_up))
        .collect();
    rows.sort_unstable();
    assert_eq!(rows, [("/", 1, 3, 0), ("/pricing", 2, 0, 2)]);
    assert!(!got.more_pages);
    assert!(got.rows.iter().all(|r| r.names.is_empty() && r.others == 0));
}

/// A site of thousands of pages: those that brought the most people, and the
/// steps still count everybody.
#[tokio::test]
async fn the_first_pages_listed_are_bounded_and_the_steps_are_not() {
    let mut evs: Vec<Event> = (0..230)
        .map(|i| lands(&format!("v{i}"), 5, &format!("/page-{i}"), "search.test"))
        .collect();
    evs.push(lands("w", 5, "/page-229", "search.test"));
    evs.push(identified("app", 5, "{}"));
    let (_dir, q) = store(&evs);
    let got = report(&q, "page").await;
    assert_eq!((got.rows.len(), got.more_pages), (200, true));
    assert!(got.rows.iter().any(|r| r.value == "/page-229"));
    assert_eq!((got.steps.visitors, got.steps.accounts), (231, 1));
    assert_eq!(got.steps.accounts_without_landing, 1);
}

/// With people measured anonymously, the visitors are those of an average
/// day, the share is made from all of them, and somebody signed in
/// anonymously is in no step.
#[tokio::test]
async fn the_steps_of_an_app_with_anonymous_users_follow_nobody_anonymous() {
    let mut evs = Vec::new();
    for day in 0..3 {
        let ids = [(VISITOR, 1), (VISITOR, 2), (USER, 4)];
        for (kind, n) in ids {
            let who = id(kind, day * 1_000 + n);
            evs.push(lands(&who, day * DAY + 1, "/", "search.test"));
        }
        evs.push(lands("user-0", day * DAY + 1, "/", "search.test"));
    }
    evs.push(identified("user-0", 1, "{}"));
    // The three days, whatever the time of the run: no event of a minute ago
    // falls before today's midnight.
    let midnight = Utc::now().date_naive().and_time(chrono::NaiveTime::MIN);
    for e in &mut evs {
        let day = (Utc::now() - e.timestamp).num_days();
        e.timestamp = midnight.and_utc() - Duration::days(day) + Duration::microseconds(1);
        e.received_at = e.timestamp;
    }
    let host = host(&evs).await;
    let got = report(&host.query, "channel").await;
    let s = &got.steps;
    assert_eq!((s.visitors, s.accounts, s.came_back), (2, 1, 1), "{s:?}");
    assert!((s.signup_rate - 1.0 / 7.0).abs() < 1e-9, "{s:?}");
    // One person in detail and two visitors a day.
    let row = &got.rows[0];
    assert_eq!((row.users, row.visitors), (1, 2), "{row:?}");
    assert_eq!((row.names[0].people, row.others), (3, 0), "{row:?}");
}

/// In cookieless mode a visitor has an id for one day, and nobody is linked
/// to the account they create: the page is told, so it gives no share.
#[tokio::test]
async fn visitors_with_an_id_of_one_day_are_told_apart() {
    let (_dir, q) = store(&people());
    assert!(!report(&q, "channel").await.steps.cookieless);
    let mut evs = people();
    evs.extend((0..4).map(|i| lands(&format!("ck_{i}"), 6, "/", "search.test")));
    let (_dir, q) = store(&evs);
    let steps = report(&q, "channel").await.steps;
    assert_eq!(steps.visitors, 7, "{steps:?}");
    assert!(steps.cookieless, "{steps:?}");
}
