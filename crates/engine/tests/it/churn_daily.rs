//! The churn rate of each day (D-375): the same as the Churn page's on the
//! same day, from the events or from the daily tables, and what a server
//! keeps of it.

use openlens_engine::churn::{Daily, Quiet, State, churn, count_days};
use openlens_featuremap::FeatureMap;

use super::churn_rollup::{drop_events, rolled_copy};
use super::lifecycle::{ev, store};
use super::*;

/// Minutes from now back to noon (UTC), `days` before yesterday.
fn noon(days: i64) -> i64 {
    let at = Utc::now().date_naive() - Duration::days(days + 1);
    let at = at.and_hms_opt(12, 0, 0).unwrap().and_utc();
    (Utc::now() - at).num_minutes()
}

/// A page view of `who` on `feature`, that many days before yesterday.
fn view(who: &str, days: i64, feature: Option<&str>) -> Event {
    Event {
        feature: feature.map(Into::into),
        role: Some(
            if who.starts_with("adm") {
                "admin"
            } else {
                "member"
            }
            .into(),
        ),
        ..ev(who, "$pageview", who, noon(days), "/", "{}")
    }
}

fn map() -> FeatureMap {
    parse(
        "churn_event: bye\nfeatures:\n  - key: write\n    name: Write a page\n    \
         entry: { routes: ['/write'] }\n",
    )
    .map
    .unwrap()
}

/// Everyone was here 100 days ago. Nobody was here today nor yesterday, so
/// that the rate as of today is that of yesterday, 14 days after.
fn people() -> Vec<Event> {
    let mut evs = Vec::new();
    for (who, days, last) in [
        ("stays", vec![100, 60, 45, 30, 18, 5], Some("write")),
        ("adm-stays", vec![100, 70, 50, 35, 24, 3], None),
        ("left", vec![100, 50, 30, 20], Some("write")),
        ("adm-left", vec![100, 40, 22], Some("write")),
        ("left-outside", vec![100, 40, 21], None),
        ("back", vec![100, 45, 25, 4], None),
        ("cancels", vec![100, 45, 25, 15, 8], Some("write")),
    ] {
        evs.push(ev(who, "$identify", who, noon(100), "/", "{}"));
        let (latest, before) = days.split_last().unwrap();
        evs.extend(before.iter().map(|d| view(who, *d, Some("search"))));
        evs.push(view(who, *latest, last));
    }
    evs.push(ev("cancels", "bye", "cancels", noon(8) + 5, "/", "{}"));
    // An error is no visit: it changes neither the days nor the last place.
    evs.push(ev("left", "$error", "left", noon(2), "/", "{}"));
    evs
}

async fn daily(q: &QueryEngine, map: Option<&FeatureMap>, f: &Filters) -> Daily {
    let b = board(q, "p", f, map.map(|m| (m, 1))).await.unwrap();
    b.home.churn.unwrap().daily.unwrap()
}

/// The last day is the rate of the tile and of the Churn page, with and
/// without a role, and the daily tables give what the events do.
#[tokio::test]
async fn the_last_day_is_the_rate_of_the_churn_page() {
    let (dir, q) = store(&people());
    let (rolled, days) = rolled_copy(dir.path()).await;
    drop_events(rolled.path(), &days);
    let tables = QueryEngine::new(rolled.path(), Limits::default());
    let map = map();
    let admins = Filters {
        role: Some("admin".into()),
        ..Filters::default()
    };
    for (map, f) in [
        (None, Filters::default()),
        (Some(&map), Filters::default()),
        (None, admins),
    ] {
        let told = daily(&q, map, &f).await;
        assert_eq!(told.state, State::Counted, "{told:?}");
        assert_eq!((told.days.len(), told.before.len()), (28, 28));
        let last = told.days.last().unwrap();
        assert!(
            last.churned > 0 && last.churned < last.active_at_start,
            "{last:?}"
        );
        assert!(last.churn_rate_range.is_some());

        let page = churn(&q, "p", map, &f, Quiet::default()).await.unwrap();
        assert_eq!(
            (last.active_at_start, last.churned),
            (page.active_at_start, page.churned_recent)
        );
        assert_eq!(page.daily.as_ref(), Some(&told));
        let b = board(&q, "p", &f, map.map(|m| (m, 1))).await.unwrap();
        assert_eq!(last.churn_rate, b.home.churn.unwrap().churn_rate);
        assert!(!told.in_detail_only);

        // The bye of the map is read from the events, which are gone.
        if map.is_none() {
            assert_eq!(daily(&tables, map, &f).await, told, "from the tables");
        }
    }
}

/// The last place is that of the last visit. Someone who cancelled left, from
/// that day on.
#[tokio::test]
async fn the_places_people_left_from_and_the_day_of_a_cancellation() {
    let (_dir, q) = store(&people());
    let map = map();
    let told = daily(&q, Some(&map), &Filters::default()).await;
    let gone = |ago: usize| told.days[27 - ago].churned;
    assert_eq!(gone(8), gone(9) + 1, "{:?}", told.days);

    let without = daily(&q, None, &Filters::default()).await;
    let places: Vec<_> = without
        .places
        .iter()
        .map(|p| (p.name.as_str(), p.people))
        .collect();
    assert_eq!(places, [("write", 2), ("Outside the features", 1)]);
    let shares: f64 = without.places.iter().map(|p| p.share).sum();
    assert!((shares - 1.0).abs() < 1e-9);
    // Of the four who stayed, two were last seen there.
    assert_eq!(without.places[0].share_stayed, Some(0.5));
}

/// A server counts the days behind the pages, once, and forgets them with an
/// erasure. A page that asks before is told so, and a role is counted at
/// once.
#[tokio::test]
async fn a_server_counts_the_days_once_and_a_page_never_waits() {
    let (_dir, q) = store(&people());
    let q = q.keeping_long();
    let all = Filters::default();
    assert_eq!(daily(&q, None, &all).await.state, State::BeingCounted);
    assert!(count_days(&q, "p", None).await.unwrap());
    assert!(!count_days(&q, "p", None).await.unwrap(), "kept");
    // Another zone reads the same days.
    let paris = Filters {
        tz: "Europe/Paris".into(),
        ..all.clone()
    };
    let told = daily(&q, None, &paris).await;
    assert_eq!(told, daily(&q, None, &all).await);
    assert_eq!(told.state, State::Counted);
    let members = Filters {
        role: Some("member".into()),
        ..all.clone()
    };
    let members = daily(&q, None, &members).await;
    assert_eq!(members.state, State::Counted);
    assert_ne!(members.days, told.days);

    q.kept().forget("p");
    assert_eq!(daily(&q, None, &all).await.state, State::BeingCounted);
    assert!(count_days(&q, "p", None).await.unwrap());
}

/// An app that is too young says when its first rate comes, and nobody at all
/// gives no date.
#[tokio::test]
async fn a_young_app_says_when_its_first_rate_comes() {
    let (_dir, q) = store(&[view("ann", 6, None), view("ann", 1, None)]);
    let told = daily(&q, None, &Filters::default()).await;
    assert_eq!((told.state, told.days.len()), (State::TooYoung, 0));
    let first = Utc::now().date_naive() - Duration::days(7) + Duration::days(28);
    assert_eq!(told.first_day, Some(first.to_string()));

    let (_dir, q) = store(&[ev("ann", "$pageview", "ann", 0, "/", "{}")]);
    let told = daily(&q, None, &Filters::default()).await;
    assert_eq!((told.state, told.first_day), (State::TooYoung, None));
}
