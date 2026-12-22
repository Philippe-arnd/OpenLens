//! The board's daily curves (#1059) on stored events: a point per day
//! over the window and as many days before it, counted as the board's
//! blocks count them, and the most used features' curves.

use super::*;
use openlens_engine::Window;

/// One page view of `user` at `ts`, on `feature` when given.
fn ev(n: usize, user: usize, feature: Option<&str>, ts: chrono::DateTime<Utc>) -> Event {
    Event {
        uuid: format!("c-{n}"),
        project: "p".into(),
        event: "$pageview".into(),
        distinct_id: format!("u{user}"),
        session_id: Some(format!("s{user}-{}", ts.timestamp())),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: feature.map(Into::into),
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some("v1".into()),
        flags: None,
        properties: "{}".into(),
    }
}

#[tokio::test]
async fn the_curves_count_each_day_of_the_window_and_the_week_before() {
    // Every event at noon UTC, counted from yesterday's, so none sits near
    // a day boundary whatever the hour the test runs at.
    let noon = (Utc::now().date_naive() - Duration::days(1))
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_utc();
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut evs = Vec::new();
    // Two people searched nine days ago and one seven days ago (the day
    // the rolling window starts in); six came yesterday, three of them
    // searching; one person three days ago.
    for u in 0..2 {
        evs.push(ev(evs.len(), u, Some("search"), noon - Duration::days(8)));
    }
    evs.push(ev(evs.len(), 7, Some("search"), noon - Duration::days(6)));
    for u in 0..6 {
        let feature = (u < 3).then_some("search");
        evs.push(ev(evs.len(), u, feature, noon));
    }
    evs.push(ev(evs.len(), 9, None, noon - Duration::days(2)));
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let f = Filters {
        window: Window::Rolling,
        ..Filters::default()
    };
    let b = board(&q, "p", &f, None).await.unwrap();
    let c = b.curves.as_ref().expect("the window draws its curves");
    assert_eq!(c.series.len(), 2 * c.days, "{c:?}");
    assert_eq!(c.days, 7);
    let (now, before) = (c.current(), c.previous());
    // Whole days: the day the rolling window starts in is entirely a day
    // before, whatever the hour, and no session is counted twice or lost.
    let seven_ago = (noon - Duration::days(6)).date_naive().to_string();
    assert_eq!(
        before.first().map(|d| d.day.as_str()),
        Some(
            (noon - Duration::days(12))
                .date_naive()
                .to_string()
                .as_str()
        )
    );
    let day = before.iter().find(|d| d.day == seven_ago).unwrap();
    assert_eq!(day.sessions, 1, "{c:?}");
    let sum = |days: &[openlens_engine::CurveDay]| days.iter().map(|d| d.sessions).sum::<i64>();
    assert_eq!((sum(now), sum(before)), (7, 3), "{c:?}");
    // Yesterday is the busiest day of the window, and busier than any
    // day before it.
    let busiest = now.iter().max_by_key(|d| d.users).unwrap();
    assert_eq!(busiest.day, noon.date_naive().to_string());
    assert!(before.iter().all(|d| d.users < busiest.users), "{c:?}");
    // A day without a session has no rate, not a zero rate.
    assert!(now.iter().any(|d| d.error_rate().is_none()));
    // The most used feature: its curve, and its users over the same whole
    // days as the curve's two halves.
    let search = c.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!(search.daily.len(), c.series.len());
    assert_eq!((search.now, search.before), (3, 3), "{search:?}");

    // The fixed windows draw two weeks the same way.
    let fixed = board(&q, "p", &Filters::default(), None).await.unwrap();
    let c = fixed.curves.as_ref().expect("two weeks");
    assert_eq!(c.series.len(), 14);
    assert_eq!(sum(c.current()), 7, "{c:?}");
}
