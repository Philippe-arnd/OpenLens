//! Goals on churn, Performance and the active people (#1327, D-388) have the
//! value that Home and the pages of these measures show.

use openlens_engine::churn::{Quiet, churn};
use openlens_engine::commands::Host;
use openlens_engine::commands::goals::{hourly, measured};
use openlens_engine::goals::{self, Goal, Spread, Status};
use openlens_engine::{Window, board};
use openlens_query::QueryEngine;

use super::anonymous_users::{self, USER, id};
use super::default_period::{ev, noon, on, store};
use super::goals_hourly::{goal, set, shop};
use super::*;

const KPIS: [&str; 3] = ["churn", "performance", "active_people"];

/// Ten weeks of an app: ten people came, three of them did not come back.
/// Every visit sent its largest paint, slow for one in four since `v2`.
fn app() -> Vec<Event> {
    let mut evs = Vec::new();
    for u in 0..10_i64 {
        let user = format!("u{u}");
        evs.push(ev(&user, "$identify", noon(60), "{}"));
        for days in [60, 50, 40, 26, 22, 12, 5, 1] {
            if u < 3 && days < 20 {
                continue;
            }
            let release = if days > 20 { "v1" } else { "v2" };
            let slow = if days > 20 { u < 7 } else { u % 4 == 0 };
            let paint = format!(
                r#"{{"$name":"LCP","$value":{},"$rating":"good"}}"#,
                if slow { 5000 } else { 900 }
            );
            for (event, props) in [("$pageview", "{}"), ("$vital", paint.as_str())] {
                evs.push(Event {
                    release: Some(release.into()),
                    ..ev(&user, event, noon(days), props)
                });
            }
        }
    }
    evs
}

async fn read(q: &QueryEngine) -> (openlens_engine::FullBoard, goals::Weekly) {
    let f = Filters::default();
    let b = board(q, "p", &f, None).await.unwrap();
    let w = goals::weekly(q, "p", None, &f).await.unwrap();
    (b, w)
}

/// One measure has one value: on Home, on its page and against its goal,
/// although the goals keep the fixed windows for the rest.
#[tokio::test]
async fn a_goal_has_the_value_of_home_and_of_the_page() {
    let (_dir, q) = store(&app());
    let (fixed, w) = read(&q).await;
    let home = board(&q, "p", &on(Window::DEFAULT_PAGE), None)
        .await
        .unwrap();
    let of = |kpi| goals::kpi_values_with(&fixed, &w, kpi).0.unwrap();

    let shown = home.performance.as_ref().unwrap();
    assert!((of("performance") - shown.now.share.unwrap()).abs() < 1e-9);
    assert_eq!(w.home.performance, shown.now);
    let window = home.window.as_ref().unwrap();
    assert_eq!(of("active_people"), window.current.users as f64);
    assert_eq!(window.current.users, 10);

    let page = churn(&q, "p", None, &Filters::default(), Quiet::default())
        .await
        .unwrap();
    assert_eq!((page.churned_recent, page.active_at_start), (3, 10));
    assert!((of("churn") - 0.3).abs() < 1e-9);
    assert_eq!(home.churn.as_ref().unwrap().churn_rate, Some(of("churn")));

    // Each has its range, or is a count; and Home gives the same reading.
    let today = Utc::now().date_naive();
    let all: Vec<Goal> = KPIS.iter().map(|k| goal(k, Vec::new())).collect();
    let standings = goals::standings(&home, None, &all, today);
    assert_eq!(standings.len(), 3, "{standings:?}");
    for s in standings {
        let behind = goals::behind(&fixed, &w, &s.kpi);
        assert_eq!(s.range, behind.spread.range(), "{}", s.kpi);
        assert_eq!(behind.spread == Spread::Exact, s.kpi == "active_people");
    }
    // The fixed windows are not those of Home: the board says nothing then.
    assert_eq!(
        goals::standings(&fixed, None, &all, today).len(),
        1,
        "churn only"
    );
}

/// Performance has a point per release, the oldest first: what a target is
/// suggested from.
#[tokio::test]
async fn performance_has_a_point_per_release() {
    let (_dir, q) = store(&app());
    let (b, w) = read(&q).await;
    let (now, series) = goals::kpi_values_with(&b, &w, "performance");
    let days: Vec<String> = [60, 12].map(|d| noon(d).date_naive().to_string()).into();
    assert_eq!(
        series.iter().map(|x| &x.0).collect::<Vec<_>>(),
        days.iter().collect::<Vec<_>>()
    );
    // Three in ten were fast with v1; of the seven who stayed, five with v2.
    assert!((series[0].1 - 0.3).abs() < 1e-9, "{series:?}");
    assert!((series[1].1 - 5.0 / 7.0).abs() < 1e-9, "{series:?}");
    let (baseline, target) = goals::suggest(now.unwrap(), &series, true, true);
    assert!(target > baseline, "{baseline} {target}");
}

/// Its point names the release and has the day of the reader, on which the
/// other pages say that it came.
#[tokio::test]
async fn a_release_that_came_near_midnight_keeps_its_name_and_its_day() {
    let late = noon(5) + Duration::minutes(11 * 60 + 30);
    let paint = r#"{"$name":"LCP","$value":900,"$rating":"good"}"#;
    let evs = [("$pageview", "{}"), ("$vital", paint)].map(|(event, props)| Event {
        release: Some("v3".into()),
        ..ev("ann", event, late, props)
    });
    let (_dir, q) = store(&evs);
    for (tz, day) in [("UTC", noon(5)), ("Asia/Tokyo", noon(4))] {
        let f = Filters {
            tz: tz.into(),
            ..Filters::default()
        };
        let w = goals::weekly(&q, "p", None, &f).await.unwrap();
        let [point] = &w.home.releases[..] else {
            panic!("one release: {:?}", w.home.releases);
        };
        assert_eq!(point.release, "v3");
        assert_eq!(point.day, day.date_naive().to_string(), "{tz}");
    }
}

/// Everyone anonymous: nobody can be seen to leave. A new goal is refused
/// with the reason, and one set before is not measured, which is not 0.
#[tokio::test]
async fn churn_needs_people_measured_in_detail() {
    let evs: Vec<Event> = (0..6)
        .flat_map(|n| {
            [2, 20, 40].map(|days| ev(&id(USER, n * 100 + days), "$pageview", noon(days), "{}"))
        })
        .collect();
    let (dir, _) = store(&evs);
    let who = anonymous_users::identity(dir.path(), "p", &evs).await;
    let q = QueryEngine::new(dir.path(), Limits::default()).with_identity(who);
    let (b, w) = read(&q).await;
    let (now, series) = goals::kpi_values_with(&b, &w, "churn");
    assert_eq!(now, None);
    let why = goals::why_not("churn", None, &b, &w).unwrap();
    assert!(why.contains("measured anonymously"), "{why}");
    let g = goal("churn", Vec::new());
    let (status, _) = goals::status(&g, now, &series, Utc::now().date_naive());
    assert_eq!(status, Status::NotMeasured);
    // People of a day are counted all the same.
    assert!(goals::kpi_values_with(&b, &w, "active_people").0.unwrap() > 0.0);
}

/// A young app has no churn yet, nor Performance without a measure.
#[tokio::test]
async fn a_measure_without_data_says_why() {
    let (_dir, q) = store(&[
        ev("ann", "$identify", noon(3), "{}"),
        ev("ann", "$pageview", noon(3), "{}"),
    ]);
    let (b, w) = read(&q).await;
    let why = |kpi| goals::why_not(kpi, None, &b, &w).unwrap();
    assert!(
        why("churn").contains("14 to 28 days ago"),
        "{}",
        why("churn")
    );
    assert!(why("performance").contains("Web Vital"));
    assert_eq!(goals::why_not("active_people", None, &b, &w), None);
}

/// A goal stored before these KPIs existed reads as it did, beside new ones.
#[tokio::test]
async fn the_goals_of_before_are_followed_beside_the_new_ones() {
    let (host, p) = shop();
    let mut all = vec![goal("error_rate", Vec::new())];
    all.extend(KPIS.iter().map(|k| goal(k, Vec::new())));
    set(&host, &p, &all);
    hourly(&host, &p).await.unwrap();
    let (rows, _) = measured(host.meta(), &p.id).unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|(_, now, _)| now.is_some()), "{rows:?}");
}
