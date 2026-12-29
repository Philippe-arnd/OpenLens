//! The people a follow-up question asks (#1131): who left a feature
//! unfinished is read from the daily tables for the days that are over
//! (#1227, D-314), and is the same people as from the events.

use openlens_engine::cohorts::members;
use openlens_engine::commands::Host;
use openlens_engine::rollups::day_features;
use openlens_flags::survey::Target;
use openlens_query::Reads;
use openlens_storage::rollup;

use super::*;
use crate::lifecycle::ev;
use crate::maintenance::TestHost;

const DAY: i64 = 24 * 60;

/// A page of the feature, its success event, then a click on the page, in
/// one session `days` ago.
fn done(who: &str, days: i64) -> Vec<Event> {
    let session = format!("{who}-{days}");
    let at = days * DAY;
    vec![
        ev(who, "$pageview", &session, at + 10, "/share", "{}"),
        ev(who, "shared", &session, at + 6, "/share", "{}"),
        ev(who, "$click", &session, at + 4, "/share", "{}"),
    ]
}

/// One event on the page of the feature, in a session of its own.
fn on(who: &str, event: &str, days: i64) -> Event {
    let session = format!("{who}-{event}-{days}");
    ev(who, event, &session, days * DAY + 60, "/share", "{}")
}

/// The same event, from something that knows no session.
fn no_session(e: Event) -> Event {
    Event {
        session_id: None,
        ..e
    }
}

#[tokio::test]
async fn who_left_a_feature_unfinished_is_the_same_from_the_daily_tables() {
    let (mut h, p) = TestHost::new();
    let map = parse(
        "features:\n  - key: share\n    name: Share\n    success: shared\n    entry: {routes: ['/share']}\n",
    )
    .map
    .unwrap();
    // Those who left it: never done, or tried again after they were done.
    let mut evs = vec![
        on("stuck", "$pageview", 5),
        no_session(on("no-session", "$pageview", 5)),
        on("again", "$pageview", 6),
        on("again-today", "$pageview", 0),
        no_session(on("again-no-session", "$click", 6)),
        // Without a session, a few minutes after the one they were done in.
        no_session(ev(
            "again-same-day",
            "$click",
            "",
            10 * DAY + 1,
            "/share",
            "{}",
        )),
    ];
    for who in ["again", "again-today", "again-no-session", "again-same-day"] {
        evs.extend(done(who, 10));
    }
    let left = [
        "again",
        "again-no-session",
        "again-same-day",
        "again-today",
        "no-session",
        "stuck",
    ];
    // Those who did not: done, and the server said so; done since the last
    // try; done, then back on the page without using it; at it now.
    // `since` tries on the day of `told`'s success: a day without a session
    // on any feature has no row in `session_feature_day`, and is read from
    // its events.
    evs.extend(done("done", 10));
    evs.extend([
        on("told", "$pageview", 8),
        no_session(on("told", "shared", 7)),
        // Said by the server, a moment after the last click of the session.
        ev(
            "told-same-day",
            "$pageview",
            "s-told",
            9 * DAY + 3,
            "/share",
            "{}",
        ),
        no_session(ev(
            "told-same-day",
            "shared",
            "",
            9 * DAY + 2,
            "/share",
            "{}",
        )),
        on("since", "$pageview", 7),
        on("since", "shared", 0),
        on("scrolled", "$scroll", 6),
        ev("busy", "$pageview", "s-busy", 1, "/share", "{}"),
    ]);
    evs.extend(done("scrolled", 10));
    for e in &mut evs {
        e.project.clone_from(&p.id);
    }
    let (mut w, _) = Writer::open(h.data_dir(), FlushPolicy::default()).unwrap();
    w.append(&evs).unwrap();
    w.flush().unwrap();

    let target = Target {
        cohort: "abandoned".into(),
        feature: Some("share".into()),
        step: None,
        idle_days: None,
        min_drop: None,
    };
    let read = async |h: &TestHost, version: i64| {
        let m = Some((&map, version));
        let read = members(h, &p.id, m, "why", &target, Utc::now()).await;
        let mut ids: Vec<String> = read.unwrap().ids.into_iter().collect();
        ids.sort();
        ids
    };
    assert_eq!(read(&h, 1).await, left, "from the events");

    h.roll_up(&p.id, &day_features(Some((&map, 1)))).await;
    let reads = Reads::default();
    h.note_reads(&reads);
    assert_eq!(read(&h, 1).await, left, "from the daily tables");
    let last = rollup::last_closed(Utc::now()).to_string();
    let read_as_events = |reads: &Reads| -> Vec<String> {
        let days = reads.take().into_iter().flat_map(|r| r.event_days);
        days.filter(|d| *d <= last).collect()
    };
    assert_eq!(read_as_events(&reads), Vec::<String>::new());
    // Days rolled up with another map say nothing of this one's features.
    assert_eq!(read(&h, 2).await, left, "with a newer map");
    assert!(!read_as_events(&reads).is_empty());
}
