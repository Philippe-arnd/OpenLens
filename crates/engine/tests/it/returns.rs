//! Who comes back, when their first visit is before the days read or out of
//! the filters: the users who had left and the weekly cohorts (D-275).

use openlens_engine::churn::Quiet;
use openlens_engine::{churn, retention_cohorts};

use super::churn_rollup::rolled_copy;
use super::*;

/// One event: who, with which role, what, how many minutes ago, and where.
type On = (&'static str, &'static str, &'static str, i64, &'static str);

fn app(events: &[On]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let stored: Vec<Event> = events
        .iter()
        .enumerate()
        .map(|(n, (user, role, event, mins_ago, environment))| Event {
            environment: (*environment).into(),
            ..mk(
                &E {
                    user,
                    role,
                    session: user,
                    event,
                    mins_ago: *mins_ago,
                    feature: None,
                    release: "v1",
                    props: "{}",
                },
                n,
            )
        })
        .collect();
    w.append(&stored).unwrap();
    w.flush().unwrap();
    dir
}

/// Someone away for longer than the 90 days read has come back too, whatever
/// the churn window, and nobody who only changed role has.
#[tokio::test]
async fn a_user_away_for_longer_than_the_days_read_came_back() {
    const DAY: i64 = 24 * 60;
    let mut events: Vec<On> = Vec::new();
    let mut seen = |user, role, days: &[i64]| {
        let visits = days
            .iter()
            .map(|d| (user, role, "$pageview", d * DAY, "production"));
        events.extend(visits);
    };
    seen("away", "admin", &[3]);
    // 85 days without a visit.
    seen("nearly", "member", &[95, 10]);
    seen(
        "regular",
        "member",
        &[95, 85, 75, 65, 55, 45, 35, 25, 15, 5],
    );
    seen("promoted", "member", &[95, 85, 75, 65, 55, 45, 35, 25, 15]);
    seen("promoted", "admin", &[5]);
    seen("new", "member", &[2]);
    for user in ["away", "nearly", "regular", "promoted"] {
        events.push((user, "member", "$identify", 200 * DAY, "production"));
    }
    events.push(("new", "member", "$identify", 2 * DAY, "production"));
    let dir = app(&events);
    let q = QueryEngine::new(dir.path(), Limits::default());

    let admins = Filters {
        role: Some("admin".into()),
        ..Filters::default()
    };
    for (after, f, back) in [
        (14, &Filters::default(), 2),
        (90, &Filters::default(), 1),
        (14, &admins, 1),
    ] {
        let map = format!("churn_after_days: {after}\nfeatures:\n  - key: x\n    name: X\n");
        let map = parse(&map).map.unwrap();
        let b = board(&q, "p", f, Some((&map, 1))).await.unwrap();
        let page = churn(&q, "p", Some(&map), f, Quiet::default())
            .await
            .unwrap();
        assert_eq!(
            (b.users.resurrected, page.resurrected, page.winback.users),
            (Some(back), back, back),
            "{after} days, {:?}",
            f.role
        );
    }
    let (rolled, _) = rolled_copy(dir.path()).await;
    let q = QueryEngine::new(rolled.path(), Limits::default());
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    assert_eq!(b.users.resurrected, Some(2), "from the daily tables");
}

/// Half of a week's new users were first seen on staging: they are in its
/// cohort on production from the day they come there, and no share of a
/// cohort is over the whole of it.
#[tokio::test]
async fn a_cohort_holds_everyone_who_comes_back_in_it() {
    let now = Utc::now();
    let week = i64::from(chrono::Datelike::weekday(&now.date_naive()).num_days_from_monday());
    // Noon on the Monday three weeks ago, `days` later.
    let at = |days: i64| {
        let noon = (now.date_naive() - Duration::days(week + 21 - days)).and_hms_opt(12, 0, 0);
        (now - noon.unwrap().and_utc()).num_minutes()
    };
    let mut events: Vec<On> = Vec::new();
    for (user, first) in [
        ("a", "production"),
        ("b", "production"),
        ("c", "staging"),
        ("d", "staging"),
    ] {
        events.push((user, "member", "$identify", at(0), first));
        events.push((user, "member", "$pageview", at(8), "production"));
    }
    events.push(("a", "member", "$pageview", at(15), "production"));
    let dir = app(&events);
    let q = QueryEngine::new(dir.path(), Limits::default());
    let cohorts = retention_cohorts(&q, "p", &Filters::default(), None)
        .await
        .unwrap();
    assert_eq!(cohorts.len(), 1, "{cohorts:?}");
    assert_eq!(cohorts[0].users, 4, "{cohorts:?}");
    assert_eq!(cohorts[0].weeks[..2], [1.0, 0.25], "{cohorts:?}");
}
