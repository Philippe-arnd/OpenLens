//! Performance (#1309): the share of the visits where every page did well,
//! on small datasets counted by hand.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_engine::performance::Performance;
use openlens_engine::{Filters, board};
use openlens_event::Event;
use openlens_query::{DayFeatures, Limits, QueryEngine};
use openlens_storage::rollup;

use super::churn_rollup::{drop_events, rolled_copy, strip};
use super::lifecycle::{ev, store};

/// An event of a visit at a given time; `value` makes it a measure.
fn at(visit: &str, ts: DateTime<Utc>, vital: Option<(&str, f64)>) -> Event {
    let (event, props) = match vital {
        None => ("$pageview", "{}".to_owned()),
        Some((name, value)) => (
            "$vital",
            format!(r#"{{"$name":"{name}","$value":{value},"$rating":"good"}}"#),
        ),
    };
    Event {
        uuid: format!("{visit}-{event}-{}-{vital:?}", ts.timestamp()),
        timestamp: ts,
        received_at: ts,
        ..ev(visit, event, visit, 0, "/", &props)
    }
}

/// The first of the three closed days that hold the visits of the window.
fn first() -> NaiveDate {
    rollup::last_closed(Utc::now()) - Duration::days(2)
}

/// The day of the only visit of the week before.
fn week_before() -> NaiveDate {
    first() - Duration::days(6)
}

/// One visit per way to be counted, and one of the week before.
fn visits() -> Vec<Event> {
    let t = |day: i64, hour: u32, minute: u32| {
        (first() + Duration::days(day))
            .and_hms_opt(hour, minute, 0)
            .unwrap()
            .and_utc()
    };
    vec![
        // Two fast pages and a slow one: not good.
        at("slow-page", t(0, 9, 0), Some(("LCP", 900.0))),
        at("slow-page", t(0, 9, 5), Some(("LCP", 5200.0))),
        at("slow-page", t(0, 9, 9), Some(("LCP", 1100.0))),
        // One measure, and it is good.
        at("one-measure", t(0, 10, 0), Some(("CLS", 0.02))),
        // No measure: not counted.
        at("silent", t(0, 11, 0), None),
        // Good before midnight, slow after it.
        at("night", t(0, 23, 50), Some(("LCP", 1000.0))),
        at("night", t(1, 0, 10), Some(("INP", 900.0))),
        // Painted only when its tab was shown: that measure does not count,
        // the other one does.
        at("background", t(1, 9, 0), Some(("LCP", 120_000.0))),
        at("background", t(1, 9, 1), Some(("INP", 90.0))),
        at("background-only", t(1, 10, 0), Some(("LCP", 120_000.0))),
        // Not a measure of Performance.
        at("first-byte", t(2, 9, 0), Some(("TTFB", 9000.0))),
        at("before", t(-6, 9, 0), Some(("LCP", 1500.0))),
    ]
}

async fn read(q: &QueryEngine, tz: &str) -> Performance {
    let f = Filters {
        tz: tz.into(),
        ..Filters::default()
    };
    let b = board(q, "p", &f, None).await.unwrap();
    b.home.performance.expect("visits sent measures")
}

fn on(p: &Performance, day: NaiveDate) -> (i64, i64) {
    let d = p.daily.iter().find(|d| d.day == day.to_string()).unwrap();
    (d.visits.good, d.visits.visits)
}

/// The number is the same from the events and from the daily table, and it
/// counts visits, not pages.
#[tokio::test]
async fn a_visit_does_well_when_no_page_of_it_does_badly() {
    let (events, q) = store(&visits());
    let want = read(&q, "UTC").await;
    // slow-page, one-measure, night and background; the second and the last
    // did well.
    assert_eq!((want.now.good, want.now.visits), (2, 4), "{want:?}");
    let before = want.before.clone().unwrap();
    assert_eq!((before.good, before.visits), (1, 1));
    let share = want.now.share.unwrap();
    let range = want.now.share_range.unwrap();
    assert!(range.low < share && share < range.high);
    // The visit over midnight is on both days, good on the first one only.
    assert_eq!(on(&want, first()), (2, 3), "{want:?}");
    assert_eq!(on(&want, first() + Duration::days(1)), (1, 2), "{want:?}");
    // A day without a measure has no share, which is not 0%.
    let quiet = first() + Duration::days(2);
    assert_eq!(on(&want, quiet), (0, 0));
    let quiet = want.daily.iter().find(|d| d.day == quiet.to_string());
    assert_eq!(quiet.unwrap().visits.share, None);
    // LCP was sent by two visits that count.
    let lcp = want.vitals.iter().find(|v| v.name == "LCP").unwrap();
    assert_eq!((lcp.visits.good, lcp.visits.visits), (1, 2), "{lcp:?}");
    assert!(lcp.p75.unwrap() > 2500.0, "of the worst values: {lcp:?}");

    // Without their events, these days can only come from the daily table.
    let (rolled, days) = rolled_copy(events.path()).await;
    drop_events(rolled.path(), &days);
    let limits = Limits::default();
    let paris = read(&q, "Europe/Paris").await;
    for (tz, want) in [("UTC", want), ("Europe/Paris", paris)] {
        let q = QueryEngine::new(rolled.path(), limits);
        assert_eq!(read(&q, tz).await, want, "{tz}");
    }
}

/// A day rolled up before the values were kept is read from its events, and
/// made again. Once its events are gone, nothing is known of it: a period
/// that holds it is absent, never made from the days that are left.
#[tokio::test]
async fn a_day_rolled_up_before_the_values_were_kept_is_filled_or_unknown() {
    let (events, q) = store(&visits());
    let want = read(&q, "UTC").await;
    let (dir, days) = rolled_copy(events.path()).await;
    let root = dir.path();
    strip(root, "session_day", |column| {
        ["lcp", "inp", "cls", "vitals"].contains(&column)
    });
    let open = || QueryEngine::new(root, Limits::default());
    assert_eq!(read(&open(), "UTC").await, want);
    let missing = rollup::missing(root, "p", Utc::now()).unwrap();
    assert_eq!(missing.len(), days.len(), "the pass makes them again");
    assert_eq!(rollup::lacking(root, "p", first()), ["session_day"]);

    drop_events(root, &[week_before()]);
    let left = read(&open(), "UTC").await;
    assert_eq!(left.before, None);
    assert_eq!(left.now, want.now);

    let day = first().to_string();
    let made = open()
        .rollup_day("p", &day, Some(&["session_day"]), &DayFeatures::default())
        .await
        .unwrap();
    assert!(rollup::write(root, "p", first(), rollup::erasures(root, "p"), &made).unwrap());
    assert!(rollup::lacking(root, "p", first()).is_empty());
    drop_events(root, &[first()]);
    assert_eq!(read(&open(), "UTC").await.now, want.now);
}
