//! An incident does not outlive its check: switched off or removed, it is
//! closed without a message; settings that cannot be read close nothing.

use openlens_engine::commands::Host;
use openlens_engine::commands::alerts::close_unwatched;
use openlens_meta::Meta;

use crate::maintenance::TestHost;

fn open(m: &Meta, project: &str) -> Vec<String> {
    let mut all: Vec<String> = m
        .incidents(project, 0)
        .unwrap()
        .into_iter()
        .filter(|i| i.2.is_none())
        .map(|i| i.0)
        .collect();
    all.sort();
    all
}

const GOALS: &str = r#"[{"id":"g1","kpi":"wau","target":10,"up":true,"deadline":"2030-01-01",
    "baseline":5,"created":"2026-01-01",
    "guardrails":[{"kpi":"success:export","limit":0.5,"up":true}]}]"#;

#[test]
fn incidents_end_with_the_check_that_opened_them() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    let set = |name: &str, value: &str| m.set_project_setting(&p.id, name, value).unwrap();
    set("app_url", "https://shop.example");
    set("uptime_targets", r#"{"production":0.999}"#);
    set("goals", GOALS);
    set(
        "environments",
        r#"{"rules":[],"monitors":[{"env":"staging","url":"https://staging.example","level":"log"}]}"#,
    );
    // Those whose check runs, those whose check is gone, and those of
    // others: jobs and alert rules close their own.
    let mut checked = [
        "budget_spent",
        "cert",
        "down",
        "env:staging:cert_expired",
        "env:staging:down",
        "guardrail:g1:success:export",
    ]
    .to_vec();
    let others = ["job:backup:missed", "rule:slow"];
    let gone = ["env:qa:down", "guardrail:g2:success:export"];
    for rule in checked.iter().chain(&others).chain(&gone) {
        m.start_incident(&p.id, rule, 10, "why").unwrap();
    }
    assert_eq!(close_unwatched(m, &p.id, 20).unwrap(), gone.len());
    let left = |checked: &[&str]| {
        let mut all: Vec<String> = checked.iter().chain(&others).map(|r| (*r).into()).collect();
        all.sort();
        all
    };
    assert_eq!(open(m, &p.id), left(&checked));
    // One switch, address, target or goal after the other.
    let steps: [(&str, &str, &[&str]); 5] = [
        (
            "alerts",
            r#"{"cert":false}"#,
            &["cert", "env:staging:cert_expired"],
        ),
        ("app_url", "", &["down"]),
        ("environments", "", &["env:staging:down"]),
        ("uptime_targets", "", &["budget_spent"]),
        ("goals", "[]", &["guardrail:g1:success:export"]),
    ];
    for (name, value, ends) in steps {
        set(name, value);
        close_unwatched(m, &p.id, 30).unwrap();
        checked.retain(|r| !ends.contains(r));
        assert_eq!(open(m, &p.id), left(&checked), "{name}");
    }
}

#[test]
fn settings_that_cannot_be_read_close_nothing() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    m.set_project_setting(&p.id, "app_url", "https://shop.example")
        .unwrap();
    m.start_incident(&p.id, "down", 10, "why").unwrap();
    m.lose_table_for_tests("settings").unwrap();
    assert!(close_unwatched(m, &p.id, 20).is_err());
    assert_eq!(open(m, &p.id), ["down"]);
}
