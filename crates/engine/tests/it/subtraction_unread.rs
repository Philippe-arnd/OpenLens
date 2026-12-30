//! The releases that the review of what each feature costs counts, and what
//! it says when they cannot be read (#1277).

use openlens_engine::commands::Host;
use openlens_engine::subtraction;
use openlens_meta::deploys::Deploy;

use super::*;
use crate::maintenance::TestHost;

#[tokio::test]
async fn releases_that_cannot_be_read_are_not_an_app_without_releases() {
    let (h, p) = TestHost::new();
    let map = parse("features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n    paths: ['src/checkout/**']\n")
        .map
        .unwrap();
    h.meta().lose_table_for_tests("deploys").unwrap();
    let s = subtraction::read(&h, &p.id, "production", &map, 1, subtraction::EFFORT_DAYS)
        .await
        .unwrap();
    let why = s.effort_unknown.unwrap();
    assert!(why.contains("could not be read"), "{why}");
    assert!(s.features.iter().all(|f| f.effort.is_none()));
}

/// A release whose deploy failed never reached anyone, and the next one has
/// its changes: it is not one more.
#[tokio::test]
async fn only_the_releases_that_are_out_count() {
    let (mut h, p) = TestHost::new();
    let map = parse("features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n    paths: ['src/checkout/**']\n")
        .map
        .unwrap();
    let now = Utc::now().timestamp();
    for (i, (name, status)) in [
        ("v1", "started"),
        ("v1", "succeeded"),
        ("v2", "failed"),
        ("v3", "succeeded"),
        ("v4", "started"),
    ]
    .into_iter()
    .enumerate()
    {
        let d = Deploy {
            environment: "production".into(),
            release: Some(name.into()),
            commit: None,
            status: status.into(),
            at: now - 86_400 + i as i64 * 60,
            source: "plain".into(),
        };
        h.meta().record_deploy(&p.id, &d, now).unwrap();
    }
    let s = subtraction::read(&h, &p.id, "production", &map, 1, subtraction::EFFORT_DAYS)
        .await
        .unwrap();
    assert_eq!(s.releases, 2, "v1 and v3");
    // The changes alone, for a list: the same count and the same reason,
    // without a query on anything.
    let reads = openlens_query::Reads::default();
    h.note_reads(&reads);
    let light = subtraction::changes(&h, &p.id, "production", &map, subtraction::EFFORT_DAYS);
    assert!(reads.take().is_empty(), "the light read runs no query");
    assert_eq!(light.releases, s.releases);
    assert_eq!(light.effort_unknown, s.effort_unknown);
    assert_eq!(
        light.features[0].effort_unknown,
        s.features[0].effort_unknown
    );
    // A period of the past leaves out what was deployed after it.
    let before = chrono::Utc::now() - chrono::Duration::days(2);
    let past = subtraction::changes_until(&h, &p.id, "production", &map, before, 28);
    assert_eq!(past.releases, 0);
}
