//! The board's blocks that count people per day of the reader's zone (the
//! daily active series, the features' active days, the daily curves) give
//! the numbers of the events in zones off UTC, over clock changes, whether a
//! closed day is read from `person_day` or from its events (#1197, D-262).
//!
//! The expected numbers are counted here, event by event, with the zone's
//! own rules: two answers of the board could share a mistake.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use chrono::{DateTime, NaiveDate, NaiveTime, Offset, TimeZone};
use chrono_tz::Tz;
use openlens_engine::Window;
use openlens_query::DayFeatures;
use openlens_storage::rollup;

use super::churn_rollup::drop_events;
use super::*;

/// An event of someone's day: its UTC hour and minute, and the feature used.
type Moment = (u32, u32, Option<&'static str>);

/// Never identified: their uses count, they do not (D-191).
const VISITOR: &str = "visitor";

/// Who comes on a day, and when. Most cross a midnight of a zone tested
/// here with one of their UTC days, or sit just after it.
const PEOPLE: [(&str, &[Moment]); 7] = [
    // Midnight in Paris is 23:00 UTC in winter and 22:00 in summer.
    (
        "across-paris",
        &[
            (21, 30, Some("search")),
            (22, 30, None),
            (23, 30, Some("search")),
        ],
    ),
    ("late", &[(22, 30, Some("search"))]),
    // In Kolkata it is 18:30.
    (
        "across-kolkata",
        &[(18, 15, Some("export")), (18, 45, Some("export"))],
    ),
    // In Los Angeles it is 08:00 in winter and 07:00 in summer.
    (
        "across-los-angeles",
        &[
            (6, 30, Some("search")),
            (7, 30, None),
            (8, 30, Some("search")),
        ],
    ),
    (
        "both-ends",
        &[(0, 15, Some("export")), (23, 45, Some("search"))],
    ),
    ("noon", &[(12, 0, Some("export"))]),
    (
        VISITOR,
        &[(21, 30, Some("search")), (23, 30, Some("search"))],
    ),
];

fn event(user: &str, ts: DateTime<Utc>, name: &str, feature: Option<&str>) -> Event {
    Event {
        uuid: format!("{user}-{}", ts.timestamp()),
        project: "p".into(),
        event: name.into(),
        distinct_id: user.into(),
        session_id: Some(format!("{user}-{}", ts.date_naive())),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: feature.map(Into::into),
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties: "{}".into(),
    }
}

/// The visits of the UTC days `first` to `last`. Everyone is away one day
/// in four, on days of their own, so a day taken for another shows.
fn visits(first: NaiveDate, last: NaiveDate) -> Vec<Event> {
    let mut out = Vec::new();
    for (k, day) in first.iter_days().take_while(|d| *d <= last).enumerate() {
        for (i, (user, moments)) in PEOPLE.iter().enumerate() {
            if (k + i).is_multiple_of(4) {
                continue;
            }
            for (hour, minute, feature) in *moments {
                let ts = day.and_hms_opt(*hour, *minute, 0).unwrap().and_utc();
                out.push(event(user, ts, "$click", *feature));
            }
        }
    }
    out
}

/// The four blocks.
#[derive(Debug, PartialEq)]
struct Blocks {
    /// The daily active series: users per day of the window.
    series: Vec<(String, i64)>,
    /// Uses, users and active days of each feature over the window.
    features: BTreeMap<String, (i64, i64, i64)>,
    /// The curve of users: per day of the window and of the days before it.
    curve: Vec<(String, i64)>,
    /// The same for each feature.
    feature_curves: BTreeMap<String, Vec<i64>>,
}

/// The blocks counted from the events, for the days `from` to `to` of `zone`.
fn counted(visits: &[Event], zone: Tz, from: NaiveDate, to: NaiveDate) -> Blocks {
    let local = |ts: DateTime<Utc>| ts.with_timezone(&zone).date_naive();
    let users = |day: NaiveDate, feature: Option<&str>| {
        let who: HashSet<&str> = visits
            .iter()
            .filter(|e| local(e.timestamp) == day && e.distinct_id != VISITOR)
            .filter(|e| feature.is_none() || e.feature.as_deref() == feature)
            .map(|e| e.distinct_id.as_str())
            .collect();
        who.len() as i64
    };
    let days = |first: NaiveDate| first.iter_days().take_while(move |d| *d <= to);
    let before = from - Duration::days((to - from).num_days() + 1);
    let features = ["export", "search"];
    Blocks {
        series: days(from)
            .map(|d| (d.to_string(), users(d, None)))
            .filter(|(_, n)| *n > 0)
            .collect(),
        features: features
            .iter()
            .map(|feature| {
                let uses: Vec<(&str, NaiveDate)> = visits
                    .iter()
                    .filter(|e| e.feature.as_deref() == Some(*feature))
                    .map(|e| (e.distinct_id.as_str(), local(e.timestamp)))
                    .filter(|(_, d)| (from..=to).contains(d))
                    .collect();
                let user_days: HashSet<(&str, NaiveDate)> = uses
                    .iter()
                    .copied()
                    .filter(|(who, _)| *who != VISITOR)
                    .collect();
                let who: HashSet<&str> = user_days.iter().map(|(who, _)| *who).collect();
                let n = (uses.len() as i64, who.len() as i64, user_days.len() as i64);
                ((*feature).to_owned(), n)
            })
            .collect(),
        curve: days(before)
            .map(|d| (d.to_string(), users(d, None)))
            .collect(),
        feature_curves: features
            .iter()
            .map(|feature| {
                let daily: Vec<i64> = days(before).map(|d| users(d, Some(*feature))).collect();
                ((*feature).to_owned(), daily)
            })
            .collect(),
    }
}

/// The blocks of the board, for the days `from` to `to` of `zone`.
async fn read(root: &Path, zone: Tz, from: NaiveDate, to: NaiveDate) -> Blocks {
    let f = Filters {
        tz: zone.name().into(),
        window: Window::Range { from, to },
        ..Filters::default()
    };
    let q = QueryEngine::new(root, Limits::default());
    let b = board(&q, "p", &f, None).await.unwrap().home;
    let curves = b.curves.unwrap();
    Blocks {
        series: b.dau_series,
        features: b
            .features
            .into_iter()
            .map(|x| (x.key, (x.uses, x.users, x.user_days)))
            .collect(),
        curve: curves
            .series
            .into_iter()
            .map(|d| (d.day, d.users))
            .collect(),
        feature_curves: curves
            .features
            .into_iter()
            .map(|c| (c.key, c.daily))
            .collect(),
    }
}

/// The board over the 7 days around `middle` counts as the events do: with
/// nothing rolled up, then with every day rolled up and without the events
/// of the days its spans hold whole, which only the rollups can count.
async fn the_board_counts_as_the_events_do(zone: Tz, middle: NaiveDate) {
    let day = |n: i64| middle + Duration::days(n);
    let (from, to) = (day(-3), day(3));
    // Wider than the window and the 7 days before it, on both sides.
    let (first, last) = (day(-13), day(6));
    let visits = visits(first, last);
    let want = counted(&visits, zone, from, to);

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(&visits).unwrap();
    // Identified today, on a day that is not rolled up.
    let now = Utc::now() - Duration::minutes(30);
    let identified: Vec<Event> = PEOPLE
        .iter()
        .filter(|(user, _)| *user != VISITOR)
        .map(|(user, _)| event(user, now, "$identify", None))
        .collect();
    w.append(&identified).unwrap();
    w.flush().unwrap();
    assert_eq!(
        read(root, zone, from, to).await,
        want,
        "{zone}, events only"
    );

    let q = QueryEngine::new(root, Limits::default());
    for d in first.iter_days().take_while(|d| *d <= last) {
        let tables = q
            .rollup_day(
                "p",
                &d.to_string(),
                Some(&["person_day"]),
                &DayFeatures::default(),
            )
            .await
            .unwrap();
        assert!(rollup::write(root, "p", d, rollup::erasures(root, "p"), &tables).unwrap());
    }
    // The days left are those where a span starts or ends, in a zone ahead
    // of UTC or behind it: cut by time, they are read from the events.
    let whole: Vec<NaiveDate> = (-9..-4).chain(-2..3).map(day).collect();
    drop_events(root, &whole);
    assert_eq!(
        read(root, zone, from, to).await,
        want,
        "{zone}, from the rollups"
    );
}

/// The last two days with a clock change in `zone`, the latest first, all
/// the days around them being closed and within the 400 a board reads.
fn clock_changes(zone: Tz) -> Vec<NaiveDate> {
    let offset = |d: NaiveDate| {
        zone.offset_from_utc_datetime(&d.and_time(NaiveTime::MIN))
            .fix()
    };
    let today = Utc::now().date_naive();
    (8..390)
        .map(|n| today - Duration::days(n))
        .filter(|d| offset(*d) != offset(*d + Duration::days(1)))
        .take(2)
        .collect()
}

#[tokio::test]
async fn paris_counts_as_the_events_do_over_its_last_clock_change() {
    let paris = chrono_tz::Europe::Paris;
    the_board_counts_as_the_events_do(paris, clock_changes(paris)[0]).await;
}

#[tokio::test]
async fn paris_counts_as_the_events_do_over_the_clock_change_before_it() {
    let paris = chrono_tz::Europe::Paris;
    the_board_counts_as_the_events_do(paris, clock_changes(paris)[1]).await;
}

#[tokio::test]
async fn kolkata_counts_as_the_events_do_with_its_half_hour() {
    let middle = Utc::now().date_naive() - Duration::days(20);
    the_board_counts_as_the_events_do(chrono_tz::Asia::Kolkata, middle).await;
}

#[tokio::test]
async fn los_angeles_counts_as_the_events_do_over_a_clock_change() {
    let zone = chrono_tz::America::Los_Angeles;
    the_board_counts_as_the_events_do(zone, clock_changes(zone)[0]).await;
}
