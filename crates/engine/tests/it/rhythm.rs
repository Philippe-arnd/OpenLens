//! The app's rhythm (#1098) on planted people who come back every day,
//! every week or every month.

use openlens_engine::Filters;
use openlens_engine::rhythm::{Cadence, MIN_PEOPLE, Rhythm, read};
use openlens_event::Event;
use openlens_featuremap::{DEFAULT_CHURN_DAYS, parse};
use openlens_query::{Limits, QueryEngine};

use super::churn_rollup::{drop_events, rolled_copy};
use super::lifecycle::{ev, store};

/// `people` people named after `name` who use `feature` every `every`
/// days, `times` times, the last time today.
pub(super) fn regulars(
    name: &str,
    people: i64,
    every: i64,
    times: i64,
    feature: &str,
) -> Vec<Event> {
    let mut evs = Vec::new();
    for i in 0..people {
        for t in 0..times {
            let who = format!("{name}-{i}");
            let session = format!("s-{who}-{t}");
            let mins = t * every * 24 * 60 + 1;
            let mut e = ev(&who, "$click", &session, mins, "/", "{}");
            e.feature = Some(feature.into());
            evs.push(e);
        }
    }
    evs
}

async fn rhythm(evs: &[Event]) -> Rhythm {
    let (_dir, q) = store(evs);
    read(&q, "p", None, &Filters::default(), true)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_weekly_app_reads_weekly_and_a_daily_one_as_today_with_no_setting() {
    let weekly = rhythm(&regulars("w", 8, 7, 8, "report")).await;
    assert_eq!(weekly.app.rhythm, Some(Cadence::Weekly), "{weekly:?}");
    assert!(weekly.windows.learnt);
    let daily = rhythm(&regulars("d", 8, 1, 20, "tasks")).await;
    assert_eq!(daily.app.rhythm, Some(Cadence::Daily), "{daily:?}");
    let monthly = rhythm(&regulars("m", 8, 30, 3, "invoice")).await;
    assert_eq!(monthly.app.rhythm, Some(Cadence::Monthly), "{monthly:?}");
    assert!(daily.windows.period_days < weekly.windows.period_days);
    assert!(weekly.windows.period_days < monthly.windows.period_days);
    // A measure: the churn window in force does not follow it.
    for r in [&weekly, &daily, &monthly] {
        assert_eq!(r.churn_in_force.days, i64::from(DEFAULT_CHURN_DAYS));
        assert!(!r.churn_in_force.set);
    }
}

/// People who came once do not hide the rhythm of those who stay, and too
/// few of those leave it unknown, with today's windows.
#[tokio::test]
async fn one_time_visitors_do_not_count_and_too_few_people_say_so() {
    let mut evs = regulars("w", 8, 7, 8, "report");
    evs.extend(regulars("once", 60, 1, 1, "home"));
    let r = rhythm(&evs).await;
    assert_eq!(r.app.rhythm, Some(Cadence::Weekly), "{r:?}");
    assert!(r.app.used_by > r.app.sample);

    let few = rhythm(&regulars("w", MIN_PEOPLE - 1, 7, 8, "report")).await;
    assert!(few.app.rhythm.is_none() && few.app.why.is_some(), "{few:?}");
    assert!(!few.windows.learnt);
    let daily = rhythm(&regulars("d", 8, 1, 20, "tasks")).await;
    assert_eq!(few.windows.period_days, daily.windows.period_days);
    assert!(few.note.contains("not known"), "{}", few.note);

    // Half every day, half every week: no one answer.
    let mut evs = regulars("d", 6, 1, 20, "tasks");
    evs.extend(regulars("w", 6, 7, 8, "report"));
    let mixed = rhythm(&evs).await;
    assert!(mixed.app.rhythm.is_none(), "{mixed:?}");
    assert!(mixed.app.low < mixed.app.high, "{mixed:?}");
    // Each feature has its own.
    let of = |k: &str| {
        let f = mixed.features.iter().find(|f| f.key == k).unwrap();
        f.interval.rhythm
    };
    assert_eq!(of("tasks"), Some(Cadence::Daily));
    assert_eq!(of("report"), Some(Cadence::Weekly));

    let none = rhythm(&[]).await;
    assert_eq!(none.app.used_by, 0);
    assert!(none.app.rhythm.is_none() && none.app.why.is_some());
}

/// The declared cadence sits beside the learnt one, and the map's
/// `churn_after_days` wins over what the rhythm suggests.
#[tokio::test]
async fn the_map_is_compared_and_its_churn_window_wins() {
    let map = parse(
        "churn_after_days: 40\nfeatures:\n  - key: report\n    name: Report\n    cadence: daily\n",
    )
    .map
    .unwrap();
    let (_dir, q) = store(&regulars("w", 8, 7, 8, "report"));
    let r = read(&q, "p", Some((&map, 1)), &Filters::default(), true)
        .await
        .unwrap();
    let report = r.features.iter().find(|f| f.key == "report").unwrap();
    assert_eq!(report.declared.as_deref(), Some("daily"));
    assert_eq!(report.differs, Some(true), "{report:?}");
    assert_eq!(r.windows.churn_after_days, 40);
    assert_eq!((r.churn_in_force.days, r.churn_in_force.set), (40, true));
}

/// The same numbers from the daily rollups, with the events gone.
#[tokio::test]
async fn closed_days_read_the_same_from_their_rollups() {
    let mut evs = regulars("w", 7, 7, 8, "report");
    evs.extend(regulars("d", 6, 1, 20, "tasks"));
    let (dir, q) = store(&evs);
    let f = Filters::default();
    let from_events = read(&q, "p", None, &f, true).await.unwrap();
    let (rolled, days) = rolled_copy(dir.path()).await;
    drop_events(rolled.path(), &days);
    let q = QueryEngine::new(rolled.path(), Limits::default());
    let from_rollups = read(&q, "p", None, &f, true).await.unwrap();
    assert_eq!(from_rollups, from_events);
}
