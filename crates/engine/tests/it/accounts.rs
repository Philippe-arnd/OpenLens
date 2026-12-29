//! The accounts that fell, where only a few are named: the board's tile
//! (D-216) and the weekly digest.

use chrono::DateTime;
use openlens_engine::Digest;
use openlens_engine::commands::accounts::tile;
use openlens_engine::digest_week::add_week;

use super::*;
use crate::alert_rules::{ev, store};
use crate::maintenance::TestHost;

/// A list by fall is in the order of the careful end of each change
/// (D-240). Large accounts that did not move come before a small one that
/// fell, more of them here than either place names.
#[tokio::test]
async fn a_small_account_that_fell_is_named_behind_large_ones_that_did_not() {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    let (before, since) = (now - Duration::days(45), now - Duration::days(5));
    let mut evs = Vec::new();
    let mut seen = |account: &str, users: usize, t: DateTime<Utc>| {
        for i in 0..users {
            let who = format!("{account}-{i}");
            let mut e = ev(i, "$pageview", &who, t, "{}");
            e.uuid = format!("{who}-{}", t.timestamp());
            e.account = Some(account.to_owned());
            evs.push(e);
        }
    };
    for stable in ["one", "two", "three", "four"] {
        seen(stable, 100, before);
        seen(stable, 100, since);
    }
    seen("small", 4, before);
    seen("small", 2, since);
    store(&h, &evs);

    let t = tile(&h, &p.id, "production").await.unwrap().unwrap();
    assert_eq!((t.listed, t.active), (5, 5));
    assert_eq!(t.falls, [("small".to_owned(), -0.5)]);

    let mut d = Digest::default();
    add_week(&h, &p.id, &mut d).await;
    let week = d.accounts.unwrap();
    assert_eq!((week.listed, week.active), (5, 5));
    assert_eq!(week.falls, [("small".to_owned(), -50)]);
}
