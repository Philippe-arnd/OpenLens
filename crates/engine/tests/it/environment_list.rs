//! The list of the environments (#1411): the first event of each host in
//! the window, and the state of each environment now.

use chrono::{Duration, NaiveTime, Utc};
use openlens_engine::commands::status_page::{EnvironmentState, environment_states};
use openlens_engine::commands::{Host, status_page};
use openlens_engine::environments::{
    Environments, Monitor, Rules, WINDOW_DAYS, environments, seed_rules,
};
use openlens_event::Event;

use super::alert_rules::{ev, store};
use super::maintenance::TestHost;

/// An event of `host`, `days` ago at noon: no clock splits the day.
fn on(n: usize, host: &str, days: i64) -> Event {
    let day = (Utc::now() - Duration::days(days)).date_naive();
    let at = day.and_time(NaiveTime::MIN).and_utc() + Duration::hours(12);
    let mut e = ev(n, "$pageview", "u1", at.min(Utc::now()), "{}");
    e.url = Some(format!("https://{host}/"));
    e
}

async fn list(evs: &[Event]) -> (Environments, Rules) {
    let (h, p) = TestHost::new();
    store(&h, evs);
    let rules = Rules::default();
    let e = environments(h.query(), &p.id, &rules).await.unwrap();
    (e, seed_rules(h.query(), &p.id, &rules).await.unwrap())
}

#[tokio::test]
async fn a_host_is_first_seen_in_the_window_and_never_claims_more() {
    assert_eq!(WINDOW_DAYS % 7, 0, "whole weeks");
    let (e, seeded) = list(&[
        on(1, "old.example.com", WINDOW_DAYS + 1),
        on(2, "gone.example.com", WINDOW_DAYS + 1),
        on(3, "old.example.com", WINDOW_DAYS),
        on(4, "old.example.com", 1),
        on(5, "new.example.com", 3),
        on(6, "new.example.com", 2),
    ])
    .await;
    assert_eq!(e.days, WINDOW_DAYS);
    let of = |host: &str| e.hosts.iter().find(|h| h.host == host);
    assert!(of("gone.example.com").is_none(), "out of the window");
    let old = of("old.example.com").unwrap();
    assert!(old.since_before, "at least as old as the window: {old:?}");
    assert_eq!(old.events, 2);
    let new = of("new.example.com").unwrap();
    assert!(!new.since_before, "{new:?}");
    assert!(new.first_seen < new.last_seen, "{new:?}");
    // The upgrade seed reads the same days.
    let mut kept: Vec<&str> = seeded.rules.iter().map(|r| r.host.as_str()).collect();
    kept.sort_unstable();
    assert_eq!(kept, ["new.example.com", "old.example.com"]);
}

fn check(h: &TestHost, project: &str, env: &str, seconds_ago: i64) {
    let probe = openlens_meta::Probe {
        ok: true,
        status: Some(200),
        ms: Some(30),
        error: None,
    };
    let at = Utc::now().timestamp() - seconds_ago;
    h.meta().record_check_in(project, env, at, &probe).unwrap();
}

#[tokio::test]
async fn an_environment_without_a_recent_check_is_never_up() {
    let (h, p) = TestHost::new();
    let monitor = |env: &str| Monitor {
        env: env.into(),
        url: format!("https://{env}.example.com"),
        level: "log".into(),
    };
    let rules = Rules {
        monitors: vec![monitor("staging"), monitor("demo"), monitor("late")],
        ..Rules::default()
    };
    check(&h, &p.id, "staging", 30);
    check(&h, &p.id, "demo", 30);
    check(&h, &p.id, "late", status_page::STALE_SECS + 60);
    // Checked until its monitor was removed.
    check(&h, &p.id, "preview", 30);
    h.meta()
        .start_incident(&p.id, "env:demo:down", Utc::now().timestamp() - 20, "x")
        .unwrap();
    let seen = ["production", "staging", "preview", "preview"].map(str::to_owned);
    let states = environment_states(h.meta(), &p.id, &rules, &seen, Utc::now()).unwrap();
    let names: Vec<&str> = states.iter().map(|s| s.environment.as_str()).collect();
    assert_eq!(names, ["production", "staging", "demo", "late", "preview"]);
    let of =
        |env: &str| -> &EnvironmentState { states.iter().find(|s| s.environment == env).unwrap() };
    assert_eq!(of("staging").state, "operational");
    assert_eq!(of("demo").state, "down");
    for env in ["production", "late", "preview"] {
        assert_eq!(of(env).state, "not_checked", "{env}");
    }
    assert!(of("late").last_check.is_some());
}
