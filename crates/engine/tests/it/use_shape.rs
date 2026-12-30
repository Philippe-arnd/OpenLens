//! The shape of use (#1105) on planted people: a core, one-time visitors,
//! and people who came, left and came back.

use openlens_engine::Filters;
use openlens_engine::rhythm::Cadence;
use openlens_engine::use_shape::{Ask, MIN_PEOPLE, Shape, read};
use openlens_event::Event;
use openlens_query::{Limits, QueryEngine, Reads};

use super::churn_rollup::{drop_events, rolled_copy};
use super::lifecycle::{ev, store};

/// `who` active once on each of the days `days` ago, on `feature`, for
/// `account`.
fn on(who: &str, days: &[i64], feature: &str, account: Option<&str>) -> Vec<Event> {
    days.iter()
        .map(|d| {
            let session = format!("s-{who}-{d}");
            let mut e = ev(who, "$click", &session, d * 24 * 60, "/", "{}");
            e.feature = Some(feature.into());
            e.account = account.map(str::to_owned);
            e.role = Some("member".into());
            e
        })
        .collect()
}

/// A week is asked for, so that the numbers do not wait for a rhythm.
const WEEK: Ask<'static> = Ask {
    period: Some(Cadence::Daily),
    feature: None,
    account: None,
    groups: true,
    accounts: true,
};

async fn shape(q: &QueryEngine, ask: Ask<'_>) -> Option<Shape> {
    read(q, "p", None, &Filters::default(), ask).await.unwrap()
}

/// Four people every day, ten once this week; three gone since last week,
/// two back after a week without use. Days 1 to 7 ago are the last period.
fn planted() -> Vec<Event> {
    let mut evs = Vec::new();
    let every: Vec<i64> = (1..=14).collect();
    for i in 0..4 {
        evs.extend(on(&format!("core-{i}"), &every, "tasks", Some("acme")));
    }
    for i in 0..10 {
        evs.extend(on(&format!("once-{i}"), &[3], "tasks", None));
    }
    for i in 0..3 {
        evs.extend(on(&format!("gone-{i}"), &[9, 11], "report", Some("left")));
    }
    for i in 0..2 {
        evs.extend(on(&format!("back-{i}"), &[2, 17], "report", None));
    }
    // Today is not a whole day: it counts nobody.
    evs.extend(on("today", &[0], "tasks", None));
    evs
}

#[tokio::test]
async fn the_curve_shows_the_core_and_the_accounting_adds_up() {
    let (dir, q) = store(&planted());
    let s = shape(&q, WEEK).await.unwrap();
    assert_eq!(s.active_days.len(), 7);
    assert_eq!(s.active_days[6], 4, "the core: {s:?}");
    assert_eq!(s.active_days[0], 12, "once: {s:?}");
    assert_eq!(s.people, 16);
    for g in &s.growth {
        assert_eq!(g.new + g.back - g.left, g.change, "{g:?}");
        assert_eq!(g.active, g.new + g.back + g.stayed, "{g:?}");
    }
    let last = s.latest().unwrap();
    assert_eq!((last.active, last.before), (16, 7), "{last:?}");
    assert_eq!(
        (last.new, last.back, last.stayed, last.left),
        (10, 2, 4, 3),
        "{last:?}"
    );
    assert!(s.sentences[0].contains("came"), "{:?}", s.sentences);

    // Per feature and role, and the accounts beside the people.
    let tasks = s.features.iter().find(|g| g.key == "tasks").unwrap();
    assert_eq!((tasks.people, tasks.active_days[6]), (14, 4), "{tasks:?}");
    assert_eq!(s.roles[0].people, s.people);
    // Two people used the report this week: too few to show.
    assert!(s.features.iter().all(|g| g.people >= MIN_PEOPLE));
    let accounts = s.accounts.as_ref().unwrap().last().unwrap();
    assert_eq!((accounts.stayed, accounts.left), (1, 1), "{accounts:?}");

    // The same people from the daily rollups, with the events gone; the
    // accounts, read from the events, are then not counted, and it is said.
    let (rolled, days) = rolled_copy(dir.path()).await;
    drop_events(rolled.path(), &days);
    let q = QueryEngine::new(rolled.path(), Limits::default());
    let r = shape(&q, WEEK).await.unwrap();
    assert_eq!((&r.growth, &r.active_days), (&s.growth, &s.active_days));
    assert_eq!((&r.features, &r.roles), (&s.features, &s.roles));
    assert!(r.accounts.is_none() && !r.notes.is_empty(), "{r:?}");
}

/// Twelve weeks are given, and each one adds up to its change, whoever came
/// and left in between.
#[tokio::test]
async fn the_change_of_each_of_the_twelve_weeks_adds_up() {
    let mut evs = Vec::new();
    // Somebody new each week, who comes every so many weeks from then on.
    for start in 0..13_i64 {
        for every in 1..=3 {
            let days: Vec<i64> = (0..=start)
                .filter(|ago| (start - ago) % every == 0)
                .map(|ago| 7 * ago + 3)
                .collect();
            evs.extend(on(&format!("p-{start}-{every}"), &days, "tasks", None));
        }
    }
    let (_dir, q) = store(&evs);
    let s = shape(&q, WEEK).await.unwrap();
    assert_eq!(s.growth.len(), 12);
    for (g, next) in s.growth.iter().zip(s.growth.iter().skip(1)) {
        assert_eq!(g.active, next.before);
        assert!(g.to < next.from);
    }
    for g in &s.growth {
        assert_eq!(g.new + g.back - g.left, g.active - g.before, "{g:?}");
        assert_eq!(g.new, 3, "{g:?}");
    }
    assert!(s.growth.iter().any(|g| g.back > 0 && g.left > 0));
}

/// #1227: the curves per role come with the one of everyone, and those per
/// feature with the rhythm of each feature, which the page shows beside them
/// (D-328).
#[tokio::test]
async fn the_curves_per_role_and_feature_cost_no_other_query() {
    let (_dir, q) = store(&planted());
    let mut queries = Vec::new();
    for groups in [false, true] {
        let reads = Reads::default();
        // As the server, which gives the blocks of a page the same scans.
        let q = q.clone().keeping_long().noting(&reads);
        q.kept().forget("p");
        let f = Filters::default();
        openlens_engine::rhythm::read(&q, "p", None, &f, true)
            .await
            .unwrap();
        let _ = reads.take();
        let ask = Ask {
            groups,
            accounts: false,
            ..WEEK
        };
        let s = shape(&q, ask).await.unwrap();
        assert_eq!(
            (s.roles.is_empty(), s.features.is_empty()),
            (!groups, !groups)
        );
        // But for whether anyone was identified, asked with each kept answer.
        let of_days = reads.take().into_iter();
        let of_days = of_days.filter(|r| !r.sql.contains("FROM persons WHERE"));
        queries.push(of_days.count());
    }
    assert_eq!(queries[0], queries[1]);
}

#[tokio::test]
async fn one_feature_or_account_alone_and_never_a_small_account() {
    let (_dir, q) = store(&planted());
    let report = shape(
        &q,
        Ask {
            feature: Some("report"),
            ..WEEK
        },
    )
    .await
    .unwrap();
    assert_eq!(report.people, 2, "{report:?}");
    // Their use before the days read is not known, and it is said.
    let said = |s: &Shape| s.notes.iter().any(|n| n.contains("counts as new"));
    assert!(said(&report), "{:?}", report.notes);
    assert!(report.features.is_empty() && report.accounts.is_none());
    let ask = Ask {
        account: Some("acme"),
        ..WEEK
    };
    let acme = shape(&q, ask).await.unwrap();
    assert_eq!((acme.people, acme.active_days[6]), (4, 4), "{acme:?}");
    assert!(!said(&acme), "their signup dates tell: {:?}", acme.notes);
    let mut evs = planted();
    evs.extend(on("core-0", &[1, 2], "export", Some("acme")));
    evs.extend(on("solo", &[1, 2, 3], "tasks", Some("tiny")));
    let (_dir, q) = store(&evs);
    let ask = Ask {
        account: Some("tiny"),
        ..WEEK
    };
    assert!(shape(&q, ask).await.is_none(), "one person is not shown");
    let ask = Ask {
        account: Some("acme"),
        feature: Some("export"),
        ..WEEK
    };
    assert!(shape(&q, ask).await.is_none(), "nor one by their feature");
}

/// The period follows the rhythm, and an unknown rhythm keeps the week
/// and says so.
#[tokio::test]
async fn the_period_follows_the_rhythm() {
    let ask = Ask::default();
    let (_dir, q) = store(&super::rhythm::regulars("w", 8, 7, 8, "report"));
    let weekly = shape(&q, ask).await.unwrap();
    assert_eq!(weekly.period_from, "rhythm");
    assert_eq!(weekly.period_days, Cadence::Weekly.period_days());
    let last = weekly.latest().unwrap();
    assert_eq!((last.stayed, last.left), (8, 0), "{last:?}");

    let (_dir, q) = store(&planted());
    let unknown = shape(&q, ask).await.unwrap();
    assert_eq!(unknown.period_from, "default");
    assert_eq!(unknown.period_days, Cadence::Daily.period_days());
    assert!(unknown.notes.iter().any(|n| n.contains("not known")));

    let (_dir, q) = store(&[]);
    let nobody = shape(&q, ask).await.unwrap();
    assert!(nobody.growth.is_empty() && nobody.sentences.is_empty());
}
