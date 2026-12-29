//! An experiment's arms count what people did since they got their variant
//! (D-280), not the 30 days read.

use openlens_engine::{Filters, variant_readout};
use openlens_featuremap::parse;

use super::lifecycle::{ev, store};

const DAY: i64 = 24 * 60;

#[tokio::test]
async fn an_arm_counts_nothing_from_before_its_variant() {
    let m = parse(
        "features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    success: search_done\n",
    )
    .map
    .unwrap();
    let (a, b) = (r#"{"$variants":"exp=a"}"#, r#"{"$variants":"exp=b"}"#);
    let (_dir, q) = store(&[
        // Used the app well for weeks; since the experiment, one session,
        // and it fails.
        ev("ann", "search_done", "s-1", 20 * DAY, "/search", "{}"),
        ev("ann", "$pageview", "s-2", 10 * DAY, "/", "{}"),
        ev("ann", "$pageview", "s-3", 60, "/", a),
        ev("ann", "$error", "s-3", 59, "/", a),
        // What came after counts, even from an event without the variant.
        ev("bob", "$pageview", "s-4", 60, "/", b),
        ev("bob", "search_done", "s-4", 59, "/search", "{}"),
    ]);
    let arms = variant_readout(&q, "p", Some(&m), &Filters::default(), "exp", &[])
        .await
        .unwrap();
    let of = |v: &str| {
        let r = arms.iter().find(|r| r.variant == v).unwrap();
        (r.all_visitors, r.reached, r.sessions, r.error_rate)
    };
    assert_eq!(of("a"), (1, 0, 1, 1.0));
    assert_eq!(of("b"), (1, 1, 1, 0.0));
}
