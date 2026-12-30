//! The people of the accounts whose amount changed (#1356), beside what the
//! store says of their subscriptions.

use openlens_engine::commands::accounts::{List, ListInput};
use openlens_engine::commands::subscriptions::{Report, ReportInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::recurring::{Kind, Recurring};
use openlens_meta::Project;
use openlens_meta::subscriptions::SubscriptionChange;

use super::*;
use crate::alert_rules::{ev, store};
use crate::maintenance::TestHost;

/// `acme` has four known users, three of them active in 30 days, and pays
/// more since 10 days; `gone` has three, none active, and left.
fn moved() -> (TestHost, Project) {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    let mut evs = Vec::new();
    for (account, users, active) in [("acme", 4, 3), ("gone", 3, 0)] {
        for i in 0..users {
            let who = format!("{account}-{i}");
            let days = if i < active { 2 } else { 45 };
            let t = now - Duration::days(days);
            h.meta()
                .identify(&p.id, &who, None, Some(account), None, t)
                .unwrap();
            let mut e = ev(i, "$pageview", &who, t, "{}");
            e.uuid = format!("seen-{who}");
            e.account = Some(account.to_owned());
            evs.push(e);
        }
    }
    store(&h, &evs);
    for (account, days, amount, status) in [
        ("acme", 120, 100.0, "active"),
        ("acme", 10, 150.0, "active"),
        ("gone", 120, 40.0, "active"),
        ("gone", 5, 0.0, "canceled"),
    ] {
        let c = SubscriptionChange {
            subscription: account.into(),
            at: (now - Duration::days(days)).timestamp_millis(),
            account: account.into(),
            plan: Some("pro".into()),
            amount,
            currency: "EUR".into(),
            months: 1,
            status: status.into(),
            seats: None,
        };
        h.meta()
            .record_subscription(&p.id, "production", &c)
            .unwrap();
    }
    (h, p)
}

async fn report(h: &TestHost, p: &Project) -> Recurring {
    let input = ReportInput {
        project: p.id.clone(),
        ..ReportInput::default()
    };
    Report::run(h, &Caller::default(), input).await.unwrap()
}

fn people(r: &Recurring) -> Vec<(&str, Kind, i64, Option<i64>)> {
    (r.currencies[0].moved.iter())
        .map(|m| (m.account.as_str(), m.kind, m.users, m.active))
        .collect()
}

#[tokio::test]
async fn an_account_that_moved_has_its_known_and_active_people() {
    let (h, p) = moved();
    let r = report(&h, &p).await;
    let want = [
        ("acme", Kind::More, 4, Some(3)),
        ("gone", Kind::Left, 3, Some(0)),
    ];
    assert_eq!(people(&r), want);
    assert!(r.first_payment.is_some() && !r.behaviour_unread, "{r:?}");
    // The same number as in the list of the accounts.
    let input = ListInput {
        project: p.id.clone(),
        sort: Some("name".into()),
        ..ListInput::default()
    };
    let list = List::run(&h, &Caller::default(), input).await.unwrap();
    let list = serde_json::to_value(&list).unwrap();
    assert_eq!(list["accounts"][0]["account"], "acme", "{list}");
    assert_eq!(list["accounts"][0]["active"], 3, "{list}");
}

/// The amounts come from the store, and the people are not known: that is not
/// an account that nobody uses.
#[tokio::test]
async fn an_account_whose_people_cannot_be_read_keeps_its_amounts() {
    let (mut h, p) = moved();
    h.fail_queries(&["account IN ("]);
    let r = report(&h, &p).await;
    let want = [("acme", Kind::More, 4, None), ("gone", Kind::Left, 3, None)];
    assert_eq!(people(&r), want);
    let acme = &r.currencies[0].moved[0];
    assert!((acme.now - 150.0).abs() < 1e-9 && (acme.before - 100.0).abs() < 1e-9);
    assert!(r.behaviour.is_none() && r.behaviour_unread, "{r:?}");
}
