//! One feature day by day (#1362): its numbers are the board's, wherever
//! the days are read from, and each part stands alone.

use chrono::{Duration, NaiveDate, Utc};
use openlens_engine::feature_trend::{Part, Trend, read};
use openlens_engine::goals::{Goal, Standing};
use openlens_engine::rollups::day_features;
use openlens_engine::{Filters, Window, board};
use openlens_event::Event;
use openlens_featuremap::{FeatureMap, parse};
use openlens_query::{Limits, QueryEngine};

use super::anonymous_users::{four_a_day, host};
use super::churn_rollup::rolled_with;
use super::lifecycle::{ev, store};
use super::users_rule::{Kind, map};

fn ago(days: i64) -> NaiveDate {
    Utc::now().date_naive() - Duration::days(days)
}

/// From `from` to `to` days ago, in the days of `tz`.
fn over(from: i64, to: i64, tz: &str) -> Filters {
    Filters {
        window: Window::Range {
            from: ago(from),
            to: ago(to),
        },
        tz: tz.into(),
        ..Filters::default()
    }
}

/// Two weeks of 12 people who come, use *search* and finish more or less
/// often, at every hour of the day.
fn weeks() -> Vec<Event> {
    let mut evs = Vec::new();
    for day in 0..14 {
        for i in 0..12_i64 {
            if (i + day) % 4 == 0 {
                continue;
            }
            let (who, s) = (format!("user-{i}"), format!("s-{i}-{day}"));
            let at = day * 1_440 + i * 110 + 5;
            evs.push(ev(&who, "$pageview", &s, at, "/", "{}"));
            if (i * day) % 3 == 1 {
                evs.push(ev(&who, "$click", &s, at - 2, "/search", "{}"));
                if i % 2 == 0 {
                    evs.push(ev(&who, "search_done", &s, at - 3, "/search", "{}"));
                }
                if i % 5 == 0 {
                    evs.push(ev(&who, "$error", &s, at - 3, "/search", "{}"));
                }
            }
        }
    }
    evs
}

async fn trend(q: &QueryEngine, m: &FeatureMap, f: &Filters) -> Trend {
    read(q, "p", (m, 1), "search", f, Some(&[])).await.unwrap()
}

/// The numbers of a period are those of the board for the same one, and the
/// same from the daily tables as from the events.
#[tokio::test]
async fn a_period_has_the_numbers_of_the_board() {
    let m = map();
    let (dir, events) = store(&weeks());
    let (rolled_dir, days) = rolled_with(dir.path(), None, &day_features(Some((&m, 1)))).await;
    assert!(days.len() > 7, "{days:?}");
    let rolled = QueryEngine::new(rolled_dir.path(), Limits::default());
    for tz in ["UTC", "Asia/Tokyo"] {
        let f = over(6, 1, tz);
        let t = trend(&events, &m, &f).await;
        assert_eq!(trend(&rolled, &m, &f).await, t, "{tz}");

        let b = board(&events, "p", &f, Some((&m, 1))).await.unwrap();
        let on_board = b.features.iter().find(|x| x.key == "search").unwrap();
        let (users, share) = (t.users.unwrap(), t.share.unwrap());
        assert_eq!(users.value, Some(on_board.users as f64), "{tz}");
        assert_eq!(share.value, on_board.share, "{tz}");
        let finished = t.finished.unwrap();
        assert_eq!(finished.value, on_board.success_rate, "{tz}");
        let v = share.value.unwrap();
        assert!(v > 0.0 && v < 1.0, "{v}");

        // A value a day, and as many days before.
        for x in [&users, &share, &finished, &t.error_sessions.unwrap()] {
            assert_eq!((x.daily.len(), x.daily_before.len()), (6, 6));
        }
        assert_eq!((t.days.len(), t.days_before.len()), (6, 6));
        assert!(t.days_before.last() < t.days.first());
        // Somebody who came back counts once in the period.
        let each_day: f64 = users.daily.iter().flatten().sum();
        assert!(each_day > users.value.unwrap(), "{users:?}");
    }
}

/// With anonymous users, a number is the average per day and a share is made
/// from the days, as on the board.
#[tokio::test]
async fn an_anonymous_app_keeps_the_shares_of_its_days() {
    let h = host(&four_a_day(|day| Kind {
        came: 4,
        used: usize::from(day == 1),
        done: usize::from(day == 1),
    }))
    .await;
    let (m, f) = (map(), over(4, 1, "UTC"));
    let t = trend(&h.query, &m, &f).await;
    let b = board(&h.query, "p", &f, Some((&m, 1))).await.unwrap();
    let on_board = b.features.iter().find(|x| x.key == "search").unwrap();
    let share = t.share.unwrap();
    assert_eq!(share.value, on_board.share);
    assert!(share.value.unwrap() < 0.25, "of the days: {share:?}");
    assert_eq!(t.users.unwrap().value, Some(on_board.users as f64));
}

/// An error elsewhere is not the feature's. The map's target is the share
/// without an error, so it is turned; its range decides.
#[tokio::test]
async fn errors_on_the_feature_stand_against_the_target_of_the_map() {
    let mut evs = Vec::new();
    for i in 0..40 {
        let (who, s) = (format!("user-{i}"), format!("s-{i}"));
        evs.push(ev(&who, "$click", &s, 1_441, "/search", "{}"));
        let at = if i % 4 == 0 { "/search" } else { "/" };
        evs.push(ev(&who, "$error", &s, 1_440, at, "{}"));
    }
    let (_dir, q) = store(&evs);
    let with = |target: f64| {
        parse(&format!(
            "features:\n  - key: search\n    name: Search\n    entry: {{ routes: ['/search'] }}\n    targets: {{ error_free_sessions: {target} }}\n"
        ))
        .map
        .unwrap()
    };
    let f = over(3, 0, "UTC");
    for (target, standing) in [
        (0.99, Standing::Worse),
        (0.75, Standing::Close),
        (0.3, Standing::Better),
    ] {
        let t = trend(&q, &with(target), &f).await;
        assert!(t.finished.is_none(), "no success event");
        let e = t.error_sessions.unwrap();
        assert_eq!((e.value, e.of), (Some(0.25), Some(40)));
        assert_eq!(e.standing, standing, "{target}: {e:?}");
    }
}

/// Performance is read on the pages of the feature: one slow answer there is
/// enough for a visit not to do well, a slow page elsewhere is not its own,
/// and a visit without a measure is not counted.
#[tokio::test]
async fn performance_is_that_of_the_visits_measured_on_its_pages() {
    let mut evs = Vec::new();
    let lcp = |ms: i64| format!(r#"{{"$name":"LCP","$value":{ms}}}"#);
    for i in 0..10 {
        let (who, s) = (format!("user-{i}"), format!("s-{i}"));
        evs.push(ev(&who, "$vital", &s, 1_441, "/search", &lcp(1_000)));
        if i < 3 {
            evs.push(ev(&who, "$vital", &s, 1_440, "/search", &lcp(5_000)));
        } else {
            evs.push(ev(&who, "$vital", &s, 1_440, "/", &lcp(9_000)));
        }
    }
    evs.push(ev(
        "silent",
        "$pageview",
        "s-silent",
        1_441,
        "/search",
        "{}",
    ));
    let (_dir, q) = store(&evs);
    for tz in ["UTC", "Asia/Tokyo"] {
        let t = trend(&q, &map(), &over(3, 0, tz)).await;
        assert!(t.unread.is_empty(), "{:?}", t.unread);
        let p = t.performance.unwrap();
        assert_eq!((p.value, p.of), (Some(0.7), Some(10)), "{tz}");
        assert_eq!((p.before, p.of_before), (None, Some(0)), "never 0%");
        assert_eq!((p.daily.len(), p.daily_before.len()), (4, 4));
        assert!(p.daily.iter().any(Option::is_some), "{p:?}");
        assert!(p.daily_before.iter().all(Option::is_none), "{p:?}");
    }
    // Nothing measured on its pages: no share.
    let (_dir, q) = store(&weeks());
    let t = trend(&q, &map(), &over(6, 1, "UTC")).await;
    let p = t.performance.unwrap();
    assert_eq!((p.value, p.of, p.daily.len()), (None, Some(0), 6));
}

/// A renamed feature is asked for by either key and keeps its goal.
#[tokio::test]
async fn a_renamed_feature_keeps_its_past() {
    let (_dir, q) = store(&weeks());
    let mut m = map();
    m.features[0].renamed_from = vec!["find".into()];
    let goal: Goal = serde_json::from_value(serde_json::json!({
        "id": "g1", "kpi": "feature_adoption:find", "target": 0.0001, "up": true,
        "deadline": ago(-30).to_string(), "baseline": 0.0, "created": ago(30).to_string()
    }))
    .unwrap();
    let f = over(6, 1, "UTC");
    let t = read(&q, "p", (&m, 1), "find", &f, Some(&[goal]))
        .await
        .unwrap();
    assert_eq!(t.key, "search");
    let share = t.share.unwrap();
    assert_eq!(share.standing, Standing::Better, "{share:?}");
    assert_eq!(share.against.unwrap().goal.as_deref(), Some("g1"));
}

/// A part that fails is named alone, and the others answer.
#[tokio::test]
async fn a_part_that_cannot_be_read_is_named_alone() {
    let (_dir, q) = store(&weeks());
    let (m, f) = (map(), over(6, 1, "UTC"));
    let q = q.failing_for_tests(&["event = '$error'"]);
    let t = trend(&q, &m, &f).await;
    assert_eq!(t.unread, [Part::ErrorSessions]);
    assert!(t.error_sessions.is_none() && t.share.is_some() && t.finished.is_some());
    let t = read(&q, "p", (&m, 1), "search", &f, None).await.unwrap();
    assert!(t.unread.contains(&Part::Goals));
    let (_dir, q) = store(&weeks());
    let q = q.failing_for_tests(&["event = '$vital'"]);
    let t = trend(&q, &m, &f).await;
    assert_eq!(t.unread, [Part::Performance]);
    assert!(t.performance.is_none() && t.error_sessions.is_some());
}

#[tokio::test]
async fn a_period_too_long_or_in_the_future_is_refused() {
    let (_dir, q) = store(&weeks());
    let m = map();
    for f in [over(95, 1, "UTC"), over(3, -2, "UTC")] {
        assert!(read(&q, "p", (&m, 1), "search", &f, None).await.is_err());
    }
    // Without a period: whole days, today left out.
    let t = trend(&q, &m, &Filters::default()).await;
    assert_eq!(t.days.last(), Some(&ago(1).to_string()));
    assert_eq!(t.days.len(), t.days_before.len());
}
