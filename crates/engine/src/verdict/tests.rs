//! The comparison's tests, out of `verdict.rs` (file length, #307).

use super::*;

fn side(release: &str, users: i64, sessions: i64, bad: i64) -> Side {
    Side {
        release: release.into(),
        users,
        sessions,
        bounced: sessions / 4,
        error_sessions: bad,
        ended_sessions: sessions,
        task_sessions: sessions / 2,
        tasks: sessions,
        avg_secs: 60.0,
        ..Side::default()
    }
}

fn against(new: &Side, before: Option<&Side>, goals: &[Goal]) -> Report {
    compare(Audience::Normal, "production", new, before, 30, goals)
}

fn check<'a>(r: &'a Report, key: &str) -> &'a Check {
    r.checks
        .iter()
        .find(|c| c.key == key)
        .unwrap_or_else(|| panic!("{key} in {:?}", r.checks))
}

/// #1145: whatever the numbers, no word on what they mean without an
/// author.
#[test]
fn a_comparison_gives_numbers_their_samples_and_interval_and_no_verdict() {
    let prev = side("v1", 150, 500, 10);
    for bad in [8, 80] {
        let r = against(&side("v2", 120, 400, bad), Some(&prev), &[]);
        assert!(r.verdict.is_none() && r.finding.is_none());
        assert_eq!(r.reasons, [NOT_ANALYSED]);
        let c = check(&r, "error_rate");
        assert_eq!((c.n, c.n_previous), (Some(400), Some(500)));
        let d = c.difference.unwrap();
        let (lo, hi) = c.interval.unwrap();
        assert!(lo < d && d < hi, "{c:?}");
        assert!(c.p_value.is_some());
        assert_eq!(lo > 0.0, bad == 80, "only the spike excludes zero: {c:?}");
        let json = serde_json::to_string(&r).unwrap();
        for word in ["healthy", "regressed", "inconclusive", "worse"] {
            assert!(!json.contains(word), "{word}: {json}");
        }
    }
}

#[test]
fn a_finding_fills_the_deprecated_verdict_with_its_conclusion_and_author() {
    let mut r = against(&side("v2", 120, 400, 8), None, &[]);
    let f = crate::findings::tests::on_release("v2", "regressed", None);
    r.set_finding(Some(f));
    assert_eq!(r.verdict.as_deref(), Some("regressed"));
    assert!(r.reasons[0].contains("by agent"), "{:?}", r.reasons);
    r.set_finding(None);
    assert!(r.verdict.is_none());
}

/// #1095: the interval holds at every look, so it is wider than one fixed
/// look would give, and it agrees with its p-value.
#[test]
fn the_interval_is_the_always_valid_one_and_agrees_with_its_p_value() {
    let ((lo, hi), p) = difference((80, 400), (10, 500)).unwrap();
    assert!((lo - 0.1153).abs() < 1e-3 && (hi - 0.2447).abs() < 1e-3);
    assert!(p < DEFAULT_FALSE_ALARM && lo > 0.0);
    let once = crate::stats::difference(80, 400, 10, 500).unwrap();
    assert!(hi - lo > once.1 - once.0, "{lo} {hi} against {once:?}");
    let ((lo, hi), p) = difference((8, 400), (10, 500)).unwrap();
    assert!(p > DEFAULT_FALSE_ALARM && lo < 0.0 && hi > 0.0);
    assert!(difference((0, 0), (1, 2)).is_none());
}

/// Three sessions get numbers at once, with an interval that says how
/// little they tell; with nothing before, the numbers come alone.
#[test]
fn a_tiny_release_has_wide_intervals_and_one_without_a_before_has_none() {
    let prev = side("v1", 150, 500, 10);
    let tiny = side("v2", 2, 3, 1);
    let r = against(&tiny, Some(&prev), &[]);
    let (lo, hi) = check(&r, "error_rate").interval.unwrap();
    assert!(hi - lo > 0.3, "wide: {lo} to {hi}");
    let r = against(&tiny, None, &[]);
    let c = check(&r, "error_rate");
    assert!(c.previous.is_none() && c.difference.is_none() && c.interval.is_none());
    assert!((c.current - 1.0 / 3.0).abs() < 1e-9);
}

/// With success events, the value compared is task completion (D-165).
#[test]
fn with_success_events_the_value_is_task_completion_else_sessions_with_a_task() {
    let with = |release: &str, succeeded: i64| Side {
        completion: true,
        features: vec![FeatureUse {
            feature: "checkout".into(),
            sessions: 400,
            succeeded,
        }],
        ..side(release, 150, 500, 10)
    };
    let r = against(&with("v2", 200), Some(&with("v1", 320)), &[]);
    let (_, hi) = check(&r, "task_completion").interval.unwrap();
    assert!(hi < 0.0);
    assert!(r.checks.iter().all(|c| c.key != "task_rate"));
    let r = against(
        &side("v2", 120, 400, 8),
        Some(&side("v1", 150, 500, 10)),
        &[],
    );
    assert!(r.checks.iter().any(|c| c.key == "task_rate"));
}

#[test]
fn a_new_error_group_is_listed_with_its_users() {
    // The insight card's own rule still stands (#1149).
    assert!(errors_regressed(400, 80, 500, 10));
    let mut fresh = side("v2", 120, 400, 8);
    fresh.new_errors = (0..NEW_ERRORS_LISTED + 2)
        .map(|i| NewError {
            fingerprint: format!("TypeError: x{i} @ app.js"),
            sample: format!("TypeError: x{i}"),
            users: 3,
            count: 5,
            server: false,
        })
        .collect();
    let r = against(&fresh, Some(&side("v1", 150, 500, 10)), &[]);
    let c = check(&r, "TypeError: x0 @ app.js");
    assert!((c.current - 3.0).abs() < 1e-9 && c.note.contains("5 times"));
    let listed = r.checks.iter().filter(|c| c.kind == "errors").count();
    assert_eq!(listed, NEW_ERRORS_LISTED);
    assert_eq!(
        r.current.new_errors.len(),
        NEW_ERRORS_LISTED + 2,
        "all kept"
    );
}

#[test]
fn a_key_server_route_is_named_and_a_release_without_stats_has_no_route() {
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
    let r = against(&broken, Some(&prev), &[]);
    let c = check(&r, "5xx:POST /api/auth/sign-in");
    assert!(c.label.contains("key action of login"), "{c:?}");
    assert!(c.interval.is_some_and(|(lo, _)| lo > 0.9), "{c:?}");
    // The same release with no server stats: the backend says nothing.
    let r = against(&side("v2", 120, 400, 8), Some(&prev), &[]);
    assert!(r.checks.iter().all(|c| c.kind != "route"));
}

#[test]
fn restarts_are_compared_as_a_rate_and_memory_is_shown_beside_them() {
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
    looping.runtime = Some(runtime(150, 600 << 20));
    let r = against(&looping, Some(&prev), &[]);
    let c = check(&r, "restarts_per_day");
    assert!(c.difference.is_some_and(|d| d > 0.0), "{c:?}");
    assert!(c.p_value.is_some_and(|p| p < 0.001), "{c:?}");
    assert!(
        r.runtime
            .as_ref()
            .and_then(|x| x.rss_growth)
            .is_some_and(|g| g > 0.0)
    );
    // No runtime stats: no runtime check and no runtime fields.
    let r = against(&side("v2", 120, 400, 8), Some(&prev), &[]);
    assert!(r.runtime.is_none() && r.checks.iter().all(|c| c.kind != "runtime"));
    let json = serde_json::to_value(&r).unwrap_or_default();
    assert!(json.get("runtime").is_none() && json["current"].get("runtime").is_none());
}

#[test]
fn a_dependency_is_given_with_its_numbers_beside_the_checks() {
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
    let without = against(&quiet, Some(&prev), &[]);
    assert!(without.dependencies.is_empty());
    let mut failing = quiet;
    failing.dependencies = vec![host(400, 12)];
    let r = against(&failing, Some(&prev), &[]);
    assert_eq!(r.checks.len(), without.checks.len(), "never a check");
    let d = r.dependencies.first().unwrap();
    assert!(d.error_rate > d.previous_error_rate && d.p95_ms > d.previous_p95_ms);
    assert_eq!((d.calls, d.previous_calls), (500, 500));
}

#[test]
fn a_guardrail_crossed_and_a_goal_are_given_with_their_bar() {
    let goal = Goal {
        id: "g".into(),
        kpi: "avg_secs".into(),
        target: 120.0,
        up: true,
        deadline: "2027-01-01".into(),
        owner: String::new(),
        baseline: 60.0,
        created: "2026-11-01".into(),
        guardrails: vec![crate::goals::Guardrail {
            kpi: "bounce_rate".into(),
            limit: 0.30,
            up: false,
        }],
        releases: None,
    };
    let mut cur = side("v2", 120, 400, 8);
    cur.bounced = 130;
    let r = against(&cur, Some(&side("v1", 150, 500, 10)), &[goal]);
    let of = |kind: &str| r.checks.iter().find(|c| c.kind == kind).unwrap();
    assert!(of("guardrail").note.contains("breached"));
    assert!(of("goal").note.contains("target 120"));
}
