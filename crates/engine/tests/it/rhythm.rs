//! The app's rhythm (#1098) on planted people who come back every day,
//! every week or every month.

use openlens_engine::Filters;
use openlens_engine::rhythm::{Cadence, MIN_PEOPLE, Rhythm, read};
use openlens_event::Event;
use openlens_featuremap::{DEFAULT_CHURN_DAYS, parse};
use openlens_query::{Limits, QueryEngine};
use openlens_storage::{FlushPolicy, Writer};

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

/// The middle and the range are those of all the people in order, when many
/// share an interval and when none is in the very middle; people without an
/// interval count as users alone.
#[tokio::test]
async fn the_range_is_read_among_all_the_people_in_order() {
    // People with each interval, in days.
    let plans: [&[(i64, i64)]; 4] = [
        &[(1, 5), (2, 9), (7, 16), (9, 1), (20, 9)],
        &[(3, 4), (8, 4)],
        &[(4, 11)],
        &[(2, 3), (5, 3), (6, 1)],
    ];
    for plan in plans {
        let mut evs = regulars("once", 7, 1, 1, "report");
        let mut all: Vec<f64> = Vec::new();
        for &(every, people) in plan {
            evs.extend(regulars(&format!("e{every}"), people, every, 4, "report"));
            all.extend((0..people).map(|_| every as f64));
        }
        let n = all.len();
        let r = rhythm(&evs).await;
        let lo = ((n as f64 / 2.0 - 0.98 * (n as f64).sqrt()).floor() as usize).max(1);
        let middle = f64::midpoint(all[n.div_ceil(2) - 1], all[n / 2]);
        let of = &r
            .features
            .iter()
            .find(|f| f.key == "report")
            .unwrap()
            .interval;
        for i in [&r.app, of] {
            assert_eq!(i.used_by, n as i64 + 7, "{plan:?} {i:?}");
            assert_eq!(i.sample, n as i64, "{plan:?} {i:?}");
            assert_eq!(i.median_days, Some(middle), "{plan:?} {i:?}");
            assert_eq!(i.low, Some(all[lo - 1]), "{plan:?} {i:?}");
            assert_eq!(i.high, Some(all[n - lo]), "{plan:?} {i:?}");
        }
    }
}

/// The page and the shape of use beside it read the 90 days once; an
/// erasure makes them read again, and only the server keeps the answer.
#[tokio::test]
async fn a_rhythm_is_shared_for_a_moment_on_the_server_alone() {
    let (dir, q) = store(&regulars("w", 8, 7, 8, "report"));
    let server = q.clone().keeping_long();
    let f = Filters::default();
    let people = async |q: &QueryEngine| read(q, "p", None, &f, true).await.unwrap().app.used_by;
    assert_eq!((people(&server).await, people(&q).await), (8, 8));
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&regulars("new", 1, 7, 8, "report")).unwrap();
    w.flush().unwrap();
    assert_eq!((people(&server).await, people(&q).await), (8, 9));
    q.kept().forget("p");
    assert_eq!(people(&server).await, 9);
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
