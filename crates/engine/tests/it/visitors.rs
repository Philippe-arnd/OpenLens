//! The board's Visitors block (#709, D-111): entry pages and channels of
//! the anonymous sessions, with their bounce and signup rates, on small
//! datasets counted by hand.

use openlens_engine::visitors::VisitorRow;
use openlens_engine::{Filters, board};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_event::Event;
use openlens_query::{DayFeatures, Limits, QueryEngine};
use openlens_storage::{FlushPolicy, Writer, rollup};

use super::churn_rollup::drop_events;
use super::lifecycle::{ev, store};

fn row<'a>(rows: &'a [VisitorRow], value: &str) -> &'a VisitorRow {
    rows.iter()
        .find(|r| r.value == value)
        .unwrap_or_else(|| panic!("{value} missing from {rows:?}"))
}

/// Two landing pages, eight anonymous visitors. On `/pricing` four land
/// from search and leave at once (single page views), and three of them
/// sign up later (`identify` links their anonymous id). On `/docs` four
/// land from social and read three pages, and only one signs up. The
/// page with more signups has the higher signup rate, the page of single
/// page views the higher bounce rate: the two orders are opposite, so a
/// swapped column shows.
#[tokio::test]
async fn the_visitors_block_ranks_entry_pages_by_signups_and_bounces() {
    let mut evs = Vec::new();
    for i in 1..=4 {
        let (anon, s) = (format!("p-anon-{i}"), format!("p-s-{i}"));
        evs.push(ev(
            &anon,
            "$pageview",
            &s,
            200,
            "/pricing",
            r#"{"$channel":"search"}"#,
        ));
    }
    for i in 1..=4 {
        let (anon, s) = (format!("d-anon-{i}"), format!("d-s-{i}"));
        evs.push(ev(
            &anon,
            "$pageview",
            &s,
            200,
            "/docs",
            r#"{"$channel":"social"}"#,
        ));
        evs.push(ev(&anon, "$pageview", &s, 198, "/docs/start", "{}"));
        evs.push(ev(&anon, "$pageview", &s, 196, "/pricing", "{}"));
    }
    let signups = [
        ("u1", "p-anon-1"),
        ("u2", "p-anon-2"),
        ("u3", "p-anon-3"),
        ("u4", "d-anon-1"),
    ];
    for (user, anon) in signups {
        let link = format!(r#"{{"$anon_distinct_id":"{anon}"}}"#);
        let s = format!("s-{user}");
        evs.push(ev(user, "$identify", &s, 150, "/signup", &link));
        evs.push(ev(user, "$pageview", &s, 149, "/app", "{}"));
    }
    let (_dir, q) = store(&evs);
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    let v = b
        .aside
        .visitors
        .expect("anonymous landings show the Visitors block");

    let (pricing, docs) = (row(&v.pages, "/pricing"), row(&v.pages, "/docs"));
    // Entry pages only: `/pricing` is also read later in the docs
    // sessions, which must not count as landings there.
    assert_eq!(pricing.sessions, docs.sessions, "{v:?}");
    assert_eq!(pricing.visitors, docs.visitors, "{v:?}");
    assert!(
        v.pages
            .iter()
            .all(|p| p.value != "/app" && p.value != "/signup"),
        "the signed-in sessions are not anonymous: {v:?}"
    );
    assert!(
        pricing.signup_rate() > docs.signup_rate() && docs.signed_up > 0,
        "{pricing:?} {docs:?}"
    );
    assert!(pricing.signed_up < pricing.visitors, "{pricing:?}");
    assert!(
        pricing.bounce_rate() > docs.bounce_rate(),
        "{pricing:?} {docs:?}"
    );
    // The block's totals are those of its rows.
    let sessions: i64 = v.pages.iter().map(|p| p.sessions).sum();
    let bounces: i64 = v.pages.iter().map(|p| p.bounces).sum();
    assert_eq!((v.sessions, v.bounces), (sessions, bounces), "{v:?}");
    assert!(v.bounces > 0 && v.bounces < v.sessions, "{v:?}");
    // Channels follow their landing page.
    let (search, social) = (row(&v.channels, "search"), row(&v.channels, "social"));
    assert!(search.signup_rate() > social.signup_rate(), "{v:?}");
    assert!(search.bounce_rate() > social.bounce_rate(), "{v:?}");
}

/// An internal tool: everyone logs in, some sessions start with page
/// views before `identify` but under the user's own id. No session is
/// anonymous, so the board shows no Visitors block.
#[tokio::test]
async fn an_internal_tool_where_everyone_is_identified_has_no_visitors_block() {
    let mut evs = Vec::new();
    for (k, who) in ["alice", "bob", "carol"].into_iter().enumerate() {
        let off = 10 * i64::try_from(k).unwrap();
        let s = format!("s-{who}");
        evs.push(ev(who, "$pageview", &s, 100 + off, "/login", "{}"));
        evs.push(ev(who, "$identify", &s, 99 + off, "/login", "{}"));
        evs.push(ev(who, "$pageview", &s, 98 + off, "/tasks", "{}"));
        // A second, single-page session: a bounce, but not a visitor's.
        evs.push(ev(
            who,
            "$pageview",
            &format!("{s}-2"),
            50 + off,
            "/tasks",
            "{}",
        ));
    }
    let (_dir, q) = store(&evs);
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    assert!(
        b.aside.visitors.is_none(),
        "no anonymous session, no Visitors block: {:?}",
        b.aside.visitors
    );
}

/// #1164: a landing and a signup in the same session hold two stored ids.
/// The visit counts, and its signup too, whichever of the two ids comes
/// first in alphabetical order; a session that starts logged in does not.
#[tokio::test]
async fn a_visit_that_ends_in_a_signup_counts_whatever_the_user_id_looks_like() {
    let block = |user: &'static str| async move {
        let anon = "0198c-anon";
        let link = format!(r#"{{"$anon_distinct_id":"{anon}"}}"#);
        let landing = r#"{"$channel":"search"}"#;
        let evs = [
            ev(anon, "$pageview", "s-1", 60, "/pricing", landing),
            // The last anonymous event and the signup at the same time.
            ev(anon, "$click", "s-1", 50, "/pricing", "{}"),
            ev(user, "$identify", "s-1", 50, "/signup", &link),
            ev(user, "$pageview", "s-1", 49, "/app", "{}"),
            // The user comes back, already logged in.
            ev(user, "$pageview", "s-2", 20, "/app", "{}"),
        ];
        let (_dir, q) = store(&evs);
        let b = board(&q, "p", &Filters::default(), None).await.unwrap();
        b.aside.visitors.expect("a visit started logged out")
    };
    let (after, before) = (block("user_42").await, block("0-first").await);
    let pricing = row(&after.pages, "/pricing");
    assert_eq!((pricing.visitors, pricing.signed_up), (1, 1), "{after:?}");
    assert_eq!(
        (after.sessions, after.pages.len()),
        (1, 1),
        "the session that starts logged in is left out: {after:?}"
    );
    assert_eq!(before, after, "the user id's order changes nothing");
}

/// [`ev`] at a given time.
fn at(who: &str, event: &str, session: &str, ts: DateTime<Utc>, path: &str, props: &str) -> Event {
    Event {
        uuid: format!("{who}-{event}-{session}-{}", ts.timestamp()),
        timestamp: ts,
        received_at: ts,
        ..ev(who, event, session, 0, path, props)
    }
}

/// Visits on closed days, one per way a session can start. Nobody is
/// identified on these days: the events of a day can go and leave `persons`.
fn closed_visits(first: NaiveDate) -> Vec<Event> {
    let t = |day: i64, hour: u32, minute: u32| {
        (first + Duration::days(day))
            .and_hms_opt(hour, minute, 0)
            .unwrap()
            .and_utc()
    };
    let (search, social) = (r#"{"$channel":"search"}"#, r#"{"$channel":"social"}"#);
    vec![
        // A bounce, and a visit of three pages.
        at("v-1", "$pageview", "s-1", t(0, 9, 0), "/pricing", search),
        at("v-2", "$pageview", "s-2", t(0, 10, 0), "/docs", social),
        at("v-2", "$pageview", "s-2", t(0, 10, 5), "/pricing", "{}"),
        at("v-2", "$click", "s-2", t(0, 10, 6), "/pricing", "{}"),
        // Over midnight: one session, which is no bounce, landed once.
        at("v-3", "$pageview", "s-3", t(0, 23, 50), "/pricing", search),
        at("v-3", "$pageview", "s-3", t(1, 0, 10), "/docs", "{}"),
        // Signs up during the visit, the click and the first event of the
        // account at the same time; the account comes first in alphabetical
        // order.
        at("v-4", "$click", "s-4", t(1, 11, 0), "/docs", "{}"),
        at(
            "account-4",
            "$pageview",
            "s-4",
            t(1, 11, 0),
            "/docs",
            social,
        ),
        // Starts logged in before midnight and goes on logged out: no
        // anonymous session, though its second day looks like one.
        at("account-4", "$pageview", "s-5", t(1, 23, 55), "/app", "{}"),
        at("v-5", "$pageview", "s-5", t(2, 0, 5), "/pricing", search),
        // Starts with a click: the landing is the page view after it.
        at("v-6", "$click", "s-6", t(2, 8, 0), "/docs", "{}"),
        at("v-6", "$pageview", "s-6", t(2, 8, 1), "/pricing", social),
        // No page view: not in the block.
        at("v-7", "$click", "s-7", t(2, 9, 0), "/docs", "{}"),
    ]
}

/// Today: the accounts, linked to visits of days already rolled up, and one
/// more visit.
fn today() -> Vec<Event> {
    let link = |anon: &str| format!(r#"{{"$anon_distinct_id":"{anon}"}}"#);
    vec![
        ev("account-1", "$identify", "s-a1", 9, "/signup", &link("v-1")),
        ev("account-4", "$identify", "s-a4", 8, "/signup", &link("v-4")),
        ev("v-8", "$pageview", "s-8", 5, "/docs", "{}"),
    ]
}

/// #1207: the block counts the same whether a closed day is read from its
/// `session_day` rows or from its events, for every way a session starts,
/// and for accounts linked after the days were rolled up.
#[tokio::test]
async fn closed_days_read_from_their_sessions_count_as_their_events() {
    let first = rollup::last_closed(Utc::now()) - Duration::days(2);
    let block = |q: QueryEngine, tz: &'static str| async move {
        let f = Filters {
            tz: tz.into(),
            ..Filters::default()
        };
        let b = board(&q, "p", &f, None).await.unwrap();
        b.aside.visitors.unwrap()
    };
    let all: Vec<Event> = closed_visits(first).into_iter().chain(today()).collect();
    let (_events, q) = store(&all);
    let want = block(q, "UTC").await;
    // Counted by hand: s-1, s-2, s-3, s-4, s-6 and s-8.
    assert_eq!(want.sessions, 6, "{want:?}");
    assert_eq!(row(&want.pages, "/pricing").sessions, 3, "{want:?}");
    assert_eq!(row(&want.pages, "/docs").signed_up, 1, "{want:?}");

    // The same visits, rolled up before the accounts were linked.
    let (dir, q) = store(&closed_visits(first));
    let days: Vec<NaiveDate> = first.iter_days().take(3).collect();
    for d in &days {
        let tables = q
            .rollup_day(
                "p",
                &d.to_string(),
                Some(&["session_day"]),
                &DayFeatures::default(),
            )
            .await
            .unwrap();
        assert!(
            rollup::write(
                dir.path(),
                "p",
                *d,
                rollup::erasures(dir.path(), "p"),
                &tables
            )
            .unwrap()
        );
    }
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&today()).unwrap();
    w.flush().unwrap();
    // Without their events, these days can only come from the rollup.
    drop_events(dir.path(), &days);
    for tz in ["UTC", "Europe/Paris"] {
        let q = QueryEngine::new(dir.path(), Limits::default());
        assert_eq!(block(q, tz).await, want, "{tz}");
    }
}
