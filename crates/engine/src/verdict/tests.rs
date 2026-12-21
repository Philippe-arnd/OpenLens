//! The verdict's tests, out of `verdict.rs` (file length, #307).

use super::*;

fn side(release: &str, users: i64, sessions: i64, bad: i64) -> Side {
    Side {
        release: release.into(),
        users,
        sessions,
        bounced: sessions / 4,
        error_sessions: bad,
        task_sessions: sessions / 2,
        tasks: sessions,
        avg_secs: 60.0,
        ..Side::default()
    }
}

#[test]
fn a_release_as_good_as_the_one_before_is_healthy() {
    let r = compare(
        "production",
        &side("v2", 120, 400, 8),
        Some(&side("v1", 150, 500, 10)),
        30,
        &[],
    );
    assert_eq!(r.verdict, Some(Verdict::Healthy), "{:?}", r.reasons);
    assert!(r.checks.iter().all(|c| c.outcome != Outcome::Worse));
}

/// With success events, the value checked is task completion (D-165):
/// fewer started tasks completed is worse even when as many sessions
/// complete one.
#[test]
fn with_success_events_fewer_completed_tasks_is_worse_whatever_the_sessions() {
    let with = |release: &str, succeeded: i64| Side {
        completion: true,
        features: vec![FeatureUse {
            feature: "checkout".into(),
            sessions: 400,
            succeeded,
        }],
        ..side(release, 150, 500, 10)
    };
    let r = compare(
        "production",
        &with("v2", 200),
        Some(&with("v1", 320)),
        30,
        &[],
    );
    let value = r.checks.iter().find(|c| c.key == "task_completion");
    assert!(
        value.is_some_and(|c| c.judged && c.outcome == Outcome::Worse),
        "{:?}",
        r.checks
    );
    assert!(r.checks.iter().all(|c| c.key != "task_rate"));
    assert_eq!(r.verdict, Some(Verdict::Regressed), "{:?}", r.reasons);
    // Without success events, the share of sessions is checked.
    let r = compare(
        "production",
        &side("v2", 120, 400, 8),
        Some(&side("v1", 150, 500, 10)),
        30,
        &[],
    );
    assert!(r.checks.iter().any(|c| c.key == "task_rate"));
}

#[test]
fn an_error_spike_or_a_new_error_makes_it_regressed() {
    let prev = side("v1", 150, 500, 10);
    let spike = compare(
        "production",
        &side("v2", 120, 400, 80),
        Some(&prev),
        30,
        &[],
    );
    assert_eq!(spike.verdict, Some(Verdict::Regressed));
    assert!(spike.reasons.iter().any(|r| r.contains("errors")));
    // The board's card says the same.
    assert!(errors_regressed(400, 80, 500, 10));
    // A new error group hitting two users, the rates unchanged.
    let mut fresh = side("v2", 120, 400, 8);
    fresh.new_errors.push(NewError {
        fingerprint: "TypeError: x @ app.js".into(),
        sample: "TypeError: x".into(),
        users: 3,
        count: 5,
        server: false,
        release: String::new(),
    });
    let r = compare("production", &fresh, Some(&prev), 30, &[]);
    assert_eq!(r.verdict, Some(Verdict::Regressed));
}

#[test]
fn a_release_that_breaks_a_key_server_route_is_regressed_and_one_without_stats_is_not_judged_on_them()
 {
    let route = |errors: i64| crate::routes::RouteStat {
        method: "POST".into(),
        route: "/api/auth/sign-in".into(),
        requests: 300,
        errors,
        buckets: {
            let mut b = vec![0; crate::routes::BUCKETS];
            b[3] = 300;
            b
        },
        max_ms: 40,
        key_of: Some("login".into()),
        ..crate::routes::RouteStat::default()
    };
    let mut prev = side("v1", 120, 400, 8);
    prev.routes = vec![route(0)];
    let mut broken = side("v2", 120, 400, 8);
    broken.routes = vec![route(300)];
    let r = compare("production", &broken, Some(&prev), 30, &[]);
    assert_eq!(r.verdict, Some(Verdict::Regressed));
    assert!(r.reasons.iter().any(|x| x.contains("key action of login")));
    // The same release with no server stats: the backend says nothing.
    let quiet = side("v2", 120, 400, 8);
    let r = compare("production", &quiet, Some(&prev), 30, &[]);
    assert!(r.checks.iter().all(|c| c.kind != "route"));
}

#[test]
fn a_crash_looping_release_is_regressed_and_memory_growth_is_only_shown() {
    let runtime = |restarts: i64, rss: i64| crate::runtime::RuntimeStat {
        starts: restarts + 2,
        restarts,
        hours: 48.0,
        rss_max_bytes: Some(rss),
        ..crate::runtime::RuntimeStat::default()
    };
    let mut prev = side("v1", 120, 400, 8);
    prev.runtime = Some(runtime(1, 200 << 20));
    let mut looping = side("v2", 120, 400, 8);
    looping.runtime = Some(runtime(150, 200 << 20));
    let r = compare("production", &looping, Some(&prev), 30, &[]);
    assert_eq!(r.verdict, Some(Verdict::Regressed), "{:?}", r.reasons);
    assert!(r.reasons.iter().any(|x| x.contains("restarts")));
    // Three times the memory, restarts as before: still healthy, the
    // growth shown.
    let mut leaking = side("v2", 120, 400, 8);
    leaking.runtime = Some(runtime(1, 600 << 20));
    let r = compare("production", &leaking, Some(&prev), 30, &[]);
    assert_eq!(r.verdict, Some(Verdict::Healthy), "{:?}", r.reasons);
    assert!(
        r.runtime
            .as_ref()
            .and_then(|x| x.rss_growth)
            .is_some_and(|g| g > 0.0)
    );
    // No runtime stats: no runtime check and no runtime fields.
    let quiet = side("v2", 120, 400, 8);
    let r = compare("production", &quiet, Some(&prev), 30, &[]);
    assert!(r.runtime.is_none() && r.checks.iter().all(|c| c.kind != "runtime"));
    let json = serde_json::to_value(&r).unwrap_or_default();
    assert!(json.get("runtime").is_none() && json["current"].get("runtime").is_none());
}

#[test]
fn a_dependency_that_fails_or_slows_down_is_shown_and_never_changes_the_outcome() {
    let host = |errors: i64, bucket: usize| crate::dependencies::DependencyStat {
        host: "api.stripe.com".into(),
        calls: 500,
        errors,
        buckets: {
            let mut b = vec![0; crate::routes::BUCKETS];
            b[bucket] = 500;
            b
        },
        max_ms: 20_000,
        ..crate::dependencies::DependencyStat::default()
    };
    let mut prev = side("v1", 150, 500, 10);
    prev.dependencies = vec![host(0, 5)];
    let quiet = side("v2", 120, 400, 8);
    let baseline = compare("production", &quiet, Some(&prev), 30, &[]);
    let mut broken = quiet.clone();
    broken.dependencies = vec![host(400, 12)];
    let r = compare("production", &broken, Some(&prev), 30, &[]);
    assert_eq!(r.verdict, baseline.verdict, "{:?}", r.reasons);
    assert_eq!(r.checks.len(), baseline.checks.len(), "never a check");
    let shown = r.dependencies.first().expect("the regression is shown");
    assert!(shown.fails_more && shown.slower);
    // A regressed release stays regressed for its own reasons, and a
    // dependency does not add one.
    let mut bad = side("v2", 120, 400, 80);
    let regressed = compare("production", &bad, Some(&prev), 30, &[]);
    bad.dependencies = vec![host(400, 12)];
    let r = compare("production", &bad, Some(&prev), 30, &[]);
    assert_eq!(r.verdict, regressed.verdict);
    assert_eq!(r.reasons, regressed.reasons);
    assert!(baseline.dependencies.is_empty());
}

#[test]
fn too_few_users_after_a_day_is_low_confidence_and_before_a_day_waits() {
    let prev = side("v1", 150, 500, 10);
    let few = side("v2", 3, 6, 0);
    let r = compare("production", &few, Some(&prev), 30, &[]);
    assert_eq!(r.verdict, Some(Verdict::NoRegressionSeenLowConfidence));
    let r = compare("production", &few, Some(&prev), 2, &[]);
    assert_eq!(r.verdict, None, "not due yet");
    // No earlier release: nothing to compare with.
    let r = compare("production", &side("v1", 150, 500, 10), None, 30, &[]);
    assert_eq!(r.verdict, Some(Verdict::Inconclusive));
}

#[test]
fn a_guardrail_the_release_breaches_is_a_regression() {
    let goal = Goal {
        id: "g".into(),
        kpi: "avg_secs".into(),
        target: 120.0,
        up: true,
        deadline: "2027-01-01".into(),
        owner: String::new(),
        baseline: 60.0,
        created: "2026-11-01".into(),
        guardrails: vec![Guardrail {
            kpi: "bounce_rate".into(),
            limit: 0.30,
            up: false,
        }],
        releases: None,
    };
    let prev = side("v1", 150, 500, 10);
    let mut cur = side("v2", 120, 400, 8);
    cur.bounced = 130;
    let r = compare("production", &cur, Some(&prev), 30, &[goal]);
    assert_eq!(r.verdict, Some(Verdict::Regressed));
    assert!(r.checks.iter().any(|c| c.kind == "goal" && !c.judged));
}
