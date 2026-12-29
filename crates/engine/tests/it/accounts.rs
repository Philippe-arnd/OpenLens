//! The accounts that fell, where only a few are named: the board's tile
//! (D-216) and the weekly digest.

use chrono::DateTime;
use openlens_engine::Digest;
use openlens_engine::commands::accounts::{List, ListInput, tile};
use openlens_engine::commands::{Caller, Command, Host};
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

/// Two accounts of three people, all active: `big` has one more.
fn two_accounts(h: &TestHost, p: &openlens_meta::Project) {
    let t = Utc::now() - Duration::days(2);
    let mut evs = Vec::new();
    for (account, users) in [("big", 4), ("other", 3)] {
        for i in 0..users {
            let who = format!("{account}-{i}");
            h.meta()
                .identify(&p.id, &who, None, Some(account), None, t)
                .unwrap();
            let mut e = ev(i, "$pageview", &who, t, "{}");
            e.uuid = format!("seen-{who}");
            e.account = Some(account.to_owned());
            evs.push(e);
        }
    }
    store(h, &evs);
}

async fn listed(h: &TestHost, p: &openlens_meta::Project) -> openlens_engine::accounts::Accounts {
    let input = ListInput {
        project: p.id.clone(),
        sort: Some("last_active".into()),
        ..ListInput::default()
    };
    List::run(h, &Caller::default(), input).await.unwrap()
}

/// An account the read was cut before is not one that nobody uses.
#[tokio::test]
async fn an_account_that_was_not_read_is_counted_apart() {
    let (mut h, p) = TestHost::new();
    two_accounts(&h, &p);
    let all = listed(&h, &p).await;
    assert_eq!((all.listed, all.active, all.unread), (2, 2, 0));
    h.limit_rows(1);
    let cut = listed(&h, &p).await;
    let names: Vec<&str> = cut.accounts.iter().map(|a| a.account.as_str()).collect();
    assert_eq!(names, ["big"]);
    assert_eq!((cut.listed, cut.active, cut.unread), (1, 1, 1));
    assert!(cut.truncated);
}

#[tokio::test]
async fn a_mood_that_cannot_be_read_is_said() {
    let (mut h, p) = TestHost::new();
    two_accounts(&h, &p);
    assert!(!listed(&h, &p).await.mood_unread);
    h.fail_queries(&["AS people FROM (SELECT account, distinct_id"]);
    let x = listed(&h, &p).await;
    assert!(x.mood_unread);
    assert_eq!(x.listed, 2, "the accounts are still read");
}
