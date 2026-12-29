//! The review of what each feature costs, when the releases cannot be read
//! (#1277).

use openlens_engine::subtraction;

use super::*;
use crate::maintenance::TestHost;

#[tokio::test]
async fn releases_that_cannot_be_read_are_not_an_app_without_releases() {
    let (h, p) = TestHost::new();
    let map = parse("features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n    paths: ['src/checkout/**']\n")
        .map
        .unwrap();
    h.meta().lose_table_for_tests("deploys").unwrap();
    let s = subtraction::read(&h, &p.id, "production", &map, 1)
        .await
        .unwrap();
    let why = s.effort_unknown.unwrap();
    assert!(why.contains("could not be read"), "{why}");
    assert!(s.features.iter().all(|f| f.effort.is_none()));
}
