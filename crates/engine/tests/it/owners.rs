//! News to the owners of features (#1113, D-206): their features first in
//! their copy of the digest, and their display name in the alerts about
//! them. Never their email, and never a new recipient.

use openlens_engine::commands::Host;
use openlens_engine::digest_week::add_week;
use openlens_engine::owners::{copies, news};
use serde_json::json;

use super::*;
use crate::alert_rules::{set, store, tick};
use crate::alert_targets::sessions;
use crate::maintenance::TestHost;

const ANA: &str = "ana@shop.example";
const BO: &str = "bo@shop.example";
const CAT: &str = "cat@shop.example";

/// Ana owns two features, by email and by name; Bo and Cat hold the same
/// display name, so the third is not routed.
fn setup() -> (TestHost, openlens_meta::Project) {
    let (h, p) = TestHost::new();
    let map = format!(
        "features:\n  - key: checkout\n    name: Checkout\n    owner: {ANA}\n    \
         entry: {{ routes: ['/checkout'] }}\n    success: order_paid\n    \
         targets: {{ completion: 0.8 }}\n  \
         - key: cart\n    name: Cart\n    owner: Sam\n    entry: {{ routes: ['/cart'] }}\n    \
         success: cart_kept\n  \
         - key: search\n    name: Search\n    owner: ana lima\n    entry: {{ routes: ['/search'] }}\n"
    );
    h.set_map(parse(&map).map.unwrap());
    for (email, name) in [(ANA, "Ana Lima"), (BO, "Sam"), (CAT, "Sam")] {
        let u = h.meta().upsert_user(email, "viewer", None).unwrap();
        h.meta()
            .update_user(&u.id, Some(name), email, "viewer", None)
            .unwrap();
    }
    (h, p)
}

#[tokio::test]
async fn an_owner_reads_their_features_first_and_nobody_is_added() {
    let (h, p) = setup();
    store(&h, &sessions(Utc::now() - Duration::days(1), true));
    let (map, v) = h.feature_map(&p.id).await.unwrap();
    let mut d = openlens_engine::digest(
        h.query(),
        &p.id,
        Some((&map, v)),
        &openlens_engine::Week::default(),
    )
    .await
    .unwrap();
    add_week(&h, &p.id, &mut d).await;
    let md = openlens_engine::digest_markdown("Shop", "https://x/p/shop", &d);

    let to = vec![ANA.to_owned(), BO.to_owned()];
    let got = news(&h, &p.id, &to, &d, "https://x").await;
    assert_eq!(got.keys().collect::<Vec<_>>(), [ANA], "{got:?}");
    let mine = &got[ANA].features;
    let keys: Vec<&str> = mine.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(keys, ["checkout", "search"], "the map's order");
    assert!(mine.iter().all(|f| f.health.is_some()), "{mine:?}");
    let week = mine[0].week.join(" ");
    assert!(week.contains("Completed tasks this week: 6"), "{week}");
    assert!(
        week.contains("Below target: Finished 60%, target 80%"),
        "{week}"
    );

    let mails = copies(&to, &md, &[("Shop".to_owned(), got)]);
    assert_eq!(mails[0], (vec![BO.to_owned()], md.clone()), "unchanged");
    assert_eq!(mails[1].0, [ANA]);
    let body = &mails[1].1;
    let first = body.find("## Your features").unwrap();
    assert!(first < body.find("- **Active people:**").unwrap(), "{body}");
    assert!(!body.contains(ANA), "never an address: {body}");

    // Ana is not a recipient: the map alone sends her nothing.
    let only_bo = [BO.to_owned()];
    assert!(news(&h, &p.id, &only_bo, &d, "https://x").await.is_empty());
    // Disabled: her copy is the digest as it is.
    let ana = h.meta().user_by_email(ANA).unwrap().unwrap();
    h.meta().set_user_disabled(&ana.id, true).unwrap();
    assert!(news(&h, &p.id, &to, &d, "https://x").await.is_empty());
}

#[tokio::test]
async fn an_alert_about_a_feature_names_its_owner_never_their_address() {
    let (h, p) = setup();
    let now = Utc::now();
    store(&h, &sessions(now - Duration::days(1), true));
    let below = |feature: &str| {
        json!({"measure": "completion", "subject": feature, "condition": "below",
            "value": 80, "window_minutes": 10080})
    };
    set(&h, &p, "paid", below("checkout")).await.unwrap();
    set(
        &h,
        &p,
        "busy",
        json!({"measure": "events", "condition": "above", "value": 1, "window_minutes": 10080}),
    )
    .await
    .unwrap();
    // Its owner's name is held by two people: named by nobody.
    set(
        &h,
        &p,
        "kept",
        json!({"measure": "success_event", "subject": "cart", "condition": "below",
            "value": 1, "window_minutes": 10080}),
    )
    .await
    .unwrap();
    tick(&h, &p, now).await;
    let sent = h.sent();
    assert_eq!(sent.len(), 3, "{sent:?}");
    let named: Vec<_> = sent.iter().filter(|m| m.1.contains("owner")).collect();
    assert_eq!(named.len(), 1, "{sent:?}");
    assert!(
        named[0].1.contains("\nFeature: Checkout (owner: Ana Lima)"),
        "{named:?}"
    );
    assert!(sent.iter().all(|m| !m.1.contains(ANA)), "{sent:?}");

    // A goal's guardrail on the feature names them too, and its end.
    let rule = "guardrail:g1:success:checkout";
    for failing in [true, true, false] {
        openlens_engine::commands::alerts::track(&h, &p.id, "Shop", rule, failing, "lower", 0)
            .await;
    }
    let guard = &h.sent()[3..];
    assert_eq!(guard.len(), 2, "{guard:?}");
    assert!(
        guard
            .iter()
            .all(|m| m.1.contains("Checkout (owner: Ana Lima)")),
        "{guard:?}"
    );
}
