//! What changed in the use of the features since the period before (#1312).

use openlens_engine::rollups::day_features;
use openlens_engine::{FeatureUse, FullBoard, Window, board, goals};
use openlens_event::Event;
use openlens_query::{Limits, QueryEngine};

use super::anonymous_users::{four_a_day, host};
use super::churn_rollup::rolled_with;
use super::default_period::{ev, noon, on, store};
use super::users_rule::{Kind, map};

/// `kind` people `days` ago, all of them identified, the first ones using
/// *search* and reaching its success. When everyone who used it finished,
/// the last person reaches its success too, but in *export*.
fn day(days: i64, kind: Kind) -> Vec<Event> {
    let mut evs = Vec::new();
    for i in 0..kind.came {
        let who = format!("p{i}");
        let mut add = |event: &str, feature: Option<&str>| {
            let mut e = ev(&who, event, noon(days), "{}");
            e.feature = feature.map(Into::into);
            evs.push(e);
        };
        add("$identify", None);
        add("$pageview", None);
        if i < kind.used {
            add("$click", Some("search"));
        }
        if i < kind.done || (kind.done == kind.used && i + 1 == kind.came) {
            let used = i < kind.used;
            add("search_done", Some(if used { "search" } else { "export" }));
        }
    }
    evs
}

/// The same day twice, `before` in the period before and `now` in this one,
/// after a visit that is old enough for both to be compared.
fn both(before: Kind, now: Kind) -> Vec<Event> {
    let old = vec![ev("visitor", "$pageview", noon(60), "{}")];
    [old, day(40, before), day(10, now)].concat()
}

fn feature<'a>(b: &'a FullBoard, key: &str) -> &'a FeatureUse {
    b.features.iter().find(|x| x.key == key).unwrap()
}

/// The board of `evs`, from the events and from the daily tables: both say
/// the same of the features.
async fn read(evs: &[Event]) -> FullBoard {
    let (dir, q) = store(evs);
    let m = map();
    let (rolled, _) = rolled_with(dir.path(), None, &day_features(Some((&m, 1)))).await;
    let tables = QueryEngine::new(rolled.path(), Limits::default());
    let f = on(Window::DEFAULT_PAGE);
    let b = board(&q, "p", &f, Some((&m, 1))).await.unwrap();
    let from_tables = board(&tables, "p", &f, Some((&m, 1))).await.unwrap();
    let said = |b: &FullBoard| serde_json::json!([b.features, b.feature_moves]);
    assert_eq!(said(&b), said(&from_tables));
    for x in &b.features {
        assert!(x.completed_users <= x.users, "{x:?}");
        let Some(before) = &x.before else { continue };
        let done = before.completed_users_before;
        assert!(done.unwrap_or(0) <= before.users_before, "{x:?}");
    }
    b
}

#[tokio::test]
async fn the_same_people_in_both_periods_are_no_clear_change() {
    let kind = Kind {
        came: 20,
        used: 10,
        done: 5,
    };
    let b = read(&both(kind, kind)).await;
    let search = feature(&b, "search");
    let before = search.before.as_ref().unwrap();
    assert_eq!((before.users_before, search.users), (10, 10));
    assert_eq!(before.completed_users_before, Some(5));
    assert_eq!(before.share_before, search.share);
    assert_eq!(before.finished_before, search.success_rate);
    for change in [before.share_change, before.finished_change] {
        let change = change.unwrap();
        assert_eq!((change.by, change.clear), (0.0, Some(false)), "{change:?}");
    }
    let moves = b.feature_moves.as_ref().unwrap();
    assert!(moves.grew.is_none() && moves.fell.is_none(), "{moves:?}");

    // Without a success event, nothing is said of who finished.
    let export = serde_json::to_value(feature(&b, "export")).unwrap();
    assert_eq!(export["users_before"], 0);
    for key in [
        "completed_users_before",
        "finished_before",
        "finished_change",
    ] {
        assert!(export.get(key).is_none(), "{key}: {export}");
    }
}

#[tokio::test]
async fn a_large_change_is_clear_and_the_feature_is_named() {
    let kind = |used| Kind {
        came: 40,
        used,
        done: used,
    };
    for (was, is) in [(4, 36), (36, 4)] {
        let b = read(&both(kind(was), kind(is))).await;
        let search = feature(&b, "search");
        let before = search.before.as_ref().unwrap();
        let change = before.share_change.unwrap();
        assert_eq!(change.clear, Some(true), "{change:?}");
        let by = search.share.unwrap() - before.share_before.unwrap();
        assert!((change.by - by).abs() < 1e-9, "{change:?}");
        // Everyone who used it finished, in both periods.
        assert_eq!(before.finished_change.unwrap().clear, Some(false));
        let moves = b.feature_moves.as_ref().unwrap();
        let named = if is > was { &moves.grew } else { &moves.fell };
        let other = if is > was { &moves.fell } else { &moves.grew };
        assert_eq!(named.as_deref(), Some("search"));
        assert!(other.is_none(), "{moves:?}");
    }
}

/// The app does not send the success event of a new map yet: who finished is
/// not known, and is not zero. Sent in one of the two periods, it is known.
#[tokio::test]
async fn a_success_event_that_never_came_is_no_zero() {
    let kind = |done| Kind {
        came: 20,
        used: 10,
        done,
    };
    let never = read(&both(kind(0), kind(0))).await;
    let search = feature(&never, "search");
    assert!(search.success_unseen && search.users > 0, "{search:?}");
    assert_eq!(search.success_rate, None);
    let before = search.before.as_ref().unwrap();
    assert_eq!(
        (before.finished_before, before.finished_change),
        (None, None)
    );
    let stopped = read(&both(kind(5), kind(0))).await;
    let search = feature(&stopped, "search");
    assert_eq!(
        (search.success_rate, search.success_unseen),
        (Some(0.0), false)
    );
}

/// Fixed windows read no period before: an end event that stopped coming is a
/// share of 0, and the goal on it is still measured.
#[tokio::test]
async fn fixed_windows_keep_the_zero_of_an_end_event_that_stopped() {
    let kind = |done| Kind {
        came: 20,
        used: 10,
        done,
    };
    let (_dir, q) = store(&both(kind(5), kind(0)));
    let (m, f) = (map(), on(Window::Fixed));
    let b = board(&q, "p", &f, Some((&m, 1))).await.unwrap();
    let search = feature(&b, "search");
    assert_eq!(
        (search.success_rate, search.success_unseen),
        (Some(0.0), false)
    );
    let w = goals::weekly(&q, "p", Some((&m, 1)), &f).await.unwrap();
    let (now, _) = goals::kpi_values_with(&b, &w, "success:search");
    assert_eq!(now, Some(0.0));
}

#[tokio::test]
async fn nothing_is_said_without_a_period_before() {
    let kind = Kind {
        came: 4,
        used: 3,
        done: 1,
    };
    let b = read(&day(10, kind)).await;
    assert!(b.feature_moves.is_none());
    let search = serde_json::to_value(feature(&b, "search")).unwrap();
    for key in ["users_before", "share_before", "share_change", "no_before"] {
        assert!(search.get(key).is_none(), "{key}: {search}");
    }
}

/// Somebody anonymous has another id every day: the shares are those of the
/// days, and no range can be made of them (D-322).
#[tokio::test]
async fn anonymous_people_give_a_change_without_a_range() {
    let evs = four_a_day(|day| Kind {
        came: 4,
        used: if day < 5 { 4 } else { 1 },
        done: 0,
    });
    let host = host(&evs).await;
    let f = on(Window::Whole { days: 4 });
    let m = map();
    let b = board(&host.query, "p", &f, Some((&m, 1))).await.unwrap();
    let before = feature(&b, "search").before.as_ref().unwrap();
    let change = before.share_change.unwrap();
    assert!(change.by > 0.0, "{change:?}");
    assert!(change.range.is_none() && change.clear.is_none());
    let moves = b.feature_moves.as_ref().unwrap();
    assert!(moves.grew.is_none(), "it is not known to be clear");
}
