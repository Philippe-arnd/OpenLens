//! The shares that a page shows beside numbers of people, in an app with
//! anonymous users (#1234, D-322): the engine makes each one from the days,
//! before their average is rounded to whole people.

use openlens_engine::{Filters, History, feature_context, role_matrix};

use super::anonymous_users::{four_a_day, host};
use super::users_rule::{Kind, map};

/// *Who uses what*: one of 4 people used search on one day of ten, which is
/// 1 user in 40 of a day and not 1 in 4.
#[tokio::test]
async fn who_uses_what_makes_its_shares_from_the_days() {
    let evs = four_a_day(|day| Kind {
        came: 4,
        used: usize::from(day == 0),
        done: 0,
    });
    let host = host(&evs).await;
    let x = role_matrix(&host.query, "p", &map(), Some(1), &Filters::default())
        .await
        .unwrap();
    let (role, feature) = ("member".to_owned(), "search".to_owned());
    assert_eq!(x.roles[0].users, 4, "of an average day");
    assert_eq!(x.cells, vec![(role.clone(), feature.clone(), 1)]);
    assert_eq!(x.shares, vec![(role, feature, 0.025)]);
}

/// A flag that one of the 4 users of search had on, on one day of ten.
#[tokio::test]
async fn a_flag_makes_its_share_of_the_users_from_the_days() {
    let mut evs = four_a_day(|_| Kind {
        came: 4,
        used: 4,
        done: 0,
    });
    let one = evs.iter().find(|e| e.event == "$click").unwrap();
    let one = one.distinct_id.clone();
    for e in evs.iter_mut().filter(|e| e.distinct_id == one) {
        e.flags = Some("beta".into());
    }
    let host = host(&evs).await;
    let (q, f) = (&host.query, Filters::default());
    let ctx = feature_context(q, "p", &map(), &History::default(), &f, "search")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ctx.health.unwrap().users, 4, "of an average day");
    assert_eq!((ctx.flags[0].users, ctx.flags[0].share), (1, Some(0.025)));
}
