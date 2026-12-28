//! Standing orders (#1090): a run is claimed once per incident, never past
//! the end, the number of runs or a stop.

use openlens_meta::Meta;
use openlens_meta::standing_orders::StandingOrder;

fn order(id: &str, max_runs: i64) -> StandingOrder {
    StandingOrder {
        id: id.into(),
        rule: "errors".into(),
        rule_seen: "x".into(),
        reaction: "flag_off".into(),
        target: "editor".into(),
        note: String::new(),
        created_at: 100,
        ends_at: 1_000,
        max_runs,
        closed_at: None,
        closed_why: None,
    }
}

#[test]
fn a_run_is_claimed_within_the_limits_only() {
    let m = Meta::in_memory().unwrap();
    let p = m.create_project("shop", None).unwrap().id;
    assert!(m.add_standing_order(&p, &order("a", 2), 2).unwrap());
    assert!(m.add_standing_order(&p, &order("b", 5), 2).unwrap());
    assert!(!m.add_standing_order(&p, &order("c", 1), 2).unwrap());
    let claim = |id: &str, incident: i64, at: i64| {
        m.claim_standing_order(&p, id, incident, at, "12%")
            .unwrap()
            .is_some()
    };
    assert!(claim("a", 200, 210));
    assert!(!claim("a", 200, 220), "the same incident");
    assert!(claim("a", 300, 310));
    assert!(!claim("a", 400, 410), "used up");
    assert!(!claim("b", 1_000, 1_000), "ended");
    assert!(m.close_standing_order(&p, "b", 500, "stopped").unwrap());
    assert!(!m.close_standing_order(&p, "b", 501, "stopped").unwrap());
    assert!(!claim("b", 600, 610), "stopped");
    assert!(!claim("nope", 600, 610));
    assert_eq!(m.standing_order_runs(&p).unwrap().len(), 2);
}
