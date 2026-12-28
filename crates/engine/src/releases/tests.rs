use super::*;

/// Days `0..` of `(release, visitors)` each.
fn days(rows: &[&[(&str, i64)]]) -> Vec<Daily> {
    rows.iter()
        .enumerate()
        .flat_map(|(i, rs)| {
            rs.iter().map(move |(r, n)| Daily {
                day: format!("2026-11-{:02}", i + 1),
                release: (*r).to_owned(),
                visitors: *n,
            })
        })
        .collect()
}

fn order(rs: &[&str]) -> Vec<String> {
    rs.iter().map(|r| (*r).to_owned()).collect()
}

fn state(daily: &[Daily], o: &[String], r: &str) -> State {
    states(daily, o)[r].0
}

#[test]
fn a_release_rolls_out_then_goes_live_and_supersedes_the_old_one() {
    let o = order(&["v1", "v2"]);
    let rolling = days(&[&[("v1", 100)], &[("v1", 80), ("v2", 20)]]);
    assert_eq!(state(&rolling, &o, "v2"), State::RollingOut);
    assert_eq!(
        state(&rolling, &o, "v1"),
        State::Live,
        "a canary does not demote it"
    );
    let live = days(&[
        &[("v1", 100)],
        &[("v1", 40), ("v2", 60)],
        &[("v1", 2), ("v2", 98)],
    ]);
    assert_eq!(state(&live, &o, "v2"), State::Live);
    assert_eq!(state(&live, &o, "v1"), State::Superseded);
    // The majority but below 95 % and never above: still rolling out.
    let most = days(&[&[("v1", 100)], &[("v1", 30), ("v2", 70)]]);
    assert_eq!(state(&most, &o, "v2"), State::RollingOut);
    assert_eq!(state(&most, &o, "v1"), State::Superseded);
}

#[test]
fn an_older_release_taking_the_majority_back_is_a_rollback() {
    let o = order(&["v1", "v2"]);
    let back = days(&[
        &[("v1", 100)],
        &[("v1", 10), ("v2", 90)],
        &[("v1", 99), ("v2", 1)],
    ]);
    assert_eq!(state(&back, &o, "v2"), State::RolledBack);
    assert_eq!(state(&back, &o, "v1"), State::Live, "back in place");
    // Shipped again and live: no longer rolled back.
    let again = days(&[
        &[("v1", 100)],
        &[("v1", 10), ("v2", 90)],
        &[("v1", 99), ("v2", 1)],
        &[("v2", 100)],
    ]);
    assert_eq!(state(&again, &o, "v2"), State::Live);
    assert_eq!(state(&again, &o, "v1"), State::Superseded);
    // A newer release after the rollback supersedes both.
    let o3 = order(&["v1", "v2", "v3"]);
    let next = days(&[
        &[("v1", 10), ("v2", 90)],
        &[("v1", 99), ("v2", 1)],
        &[("v3", 100)],
    ]);
    assert_eq!(state(&next, &o3, "v2"), State::Superseded);
    assert_eq!(state(&next, &o3, "v3"), State::Live);
}

#[test]
fn a_release_never_in_the_majority_is_superseded_by_a_newer_one() {
    let o = order(&["v1", "v2", "v3"]);
    let skipped = days(&[&[("v1", 90), ("v2", 10)], &[("v1", 10), ("v3", 90)]]);
    assert_eq!(state(&skipped, &o, "v2"), State::Superseded);
    // A canary next to an older majority keeps rolling out.
    let canary = days(&[&[("v1", 95), ("v2", 5)], &[("v1", 90), ("v2", 10)]]);
    assert_eq!(state(&canary, &o, "v2"), State::RollingOut);
}

#[test]
fn the_shares_are_of_the_latest_day() {
    let o = order(&["v1", "v2"]);
    let s = states(&days(&[&[("v1", 100)], &[("v1", 1), ("v2", 3)]]), &o);
    assert!(s["v2"].1 > s["v1"].1);
    assert!((s["v1"].1 + s["v2"].1 - 1.0).abs() < 1e-9);
}

#[test]
fn deploys_give_the_deploy_time_and_list_failed_deploys_with_no_traffic() {
    let row = |name: &str| Release {
        release: name.into(),
        environment: PRODUCTION.into(),
        state: State::Live,
        share: 1.0,
        first_seen: String::new(),
        last_seen: String::new(),
        users: 3,
        all_visitors: 3,
        events: 3,
        staging_secs: None,
        staged_as: None,
        deployed_at: None,
        deploy: None,
        verdict: None,
        reasons: Vec::new(),
        runtime: None,
        batch: None,
        baseline: None,
    };
    let dep = |release: Option<&str>, status: Status, at: i64| Deploy {
        environment: PRODUCTION.into(),
        release: release.map(str::to_owned),
        commit: None,
        status: status.as_str().into(),
        at,
        source: "plain".into(),
    };
    let mut rs = vec![row("v1")];
    let seen = [Seen {
        environment: PRODUCTION.into(),
        release: "v1".into(),
        first: 1_000,
    }];
    let deploys = [
        dep(Some("v1"), Status::Started, 900),
        dep(Some("v1"), Status::Succeeded, 950),
        dep(Some("v2"), Status::Started, 2_000),
        dep(Some("v2"), Status::Failed, 2_100),
        // Unnamed: only the latest one still deploying is listed.
        dep(None, Status::Started, 3_000),
        dep(None, Status::Succeeded, 3_100),
    ];
    let listed = with_deploys(&mut rs, &deploys, &seen, None, "UTC");
    assert_eq!(listed.len(), deploys.len());
    assert_eq!(listed[0].status, Status::Succeeded, "newest first");
    assert_eq!(rs[0].deploy, Some(Status::Succeeded));
    assert!(rs[0].deployed_at.is_some());
    let v2: Vec<_> = rs.iter().filter(|r| r.release == "v2").collect();
    assert_eq!(v2.len(), 1, "a start and its failure are one row");
    assert_eq!((v2[0].state, v2[0].users), (State::Failed, 0));
    let unnamed: Vec<_> = rs
        .iter()
        .filter(|r| r.release.starts_with("deploy "))
        .collect();
    assert_eq!(unnamed.len(), 1);
    assert_eq!(unnamed[0].state, State::Deploying);
}

/// #986, as seen on Kanban: one container, so one live release. v1 ran
/// before the records, v2 and v3 were deployed and replaced minutes
/// later with no traffic, v4 is the latest deploy while a tab still
/// sends v1 the same day (50/50 by users).
#[test]
fn with_deploy_records_the_latest_succeeded_deploy_is_the_only_live_release() {
    let row = |name: &str| Release {
        release: name.into(),
        environment: PRODUCTION.into(),
        state: State::RollingOut,
        share: 0.5,
        first_seen: String::new(),
        last_seen: String::new(),
        users: 1,
        all_visitors: 1,
        events: 9,
        staging_secs: None,
        staged_as: None,
        deployed_at: None,
        deploy: None,
        verdict: None,
        reasons: Vec::new(),
        runtime: None,
        batch: None,
        baseline: None,
    };
    let dep = |release: &str, at: i64| Deploy {
        environment: PRODUCTION.into(),
        release: Some(release.to_owned()),
        commit: None,
        status: Status::Succeeded.as_str().into(),
        at,
        source: "cli".into(),
    };
    let seen = |release: &str, first: i64| Seen {
        environment: PRODUCTION.into(),
        release: release.into(),
        first,
    };
    let state = |rs: &[Release], name: &str| rs.iter().find(|r| r.release == name).map(|r| r.state);
    let mut rs = vec![row("v1"), row("v4")];
    let seen = [seen("v1", 100), seen("v4", 2_000)];
    let deploys = [dep("v2", 1_000), dep("v3", 1_500), dep("v4", 1_800)];
    with_deploys(&mut rs, &deploys, &seen, None, "UTC");
    assert_eq!(state(&rs, "v4"), Some(State::Live));
    for old in ["v1", "v2", "v3"] {
        assert_eq!(state(&rs, old), Some(State::Superseded), "{old}");
    }
    let v1 = rs.iter().find(|r| r.release == "v1").unwrap();
    assert!((v1.share - 0.5).abs() < f64::EPSILON, "its share stays");

    // Records behind the traffic: a release first seen after the latest
    // deploy, with none of its own, keeps the traffic's states.
    let mut rs = vec![row("v1"), row("v4"), row("v5")];
    let late = [
        Seen {
            environment: PRODUCTION.into(),
            release: "v1".into(),
            first: 100,
        },
        Seen {
            environment: PRODUCTION.into(),
            release: "v4".into(),
            first: 2_000,
        },
        Seen {
            environment: PRODUCTION.into(),
            release: "v5".into(),
            first: 3_000,
        },
    ];
    with_deploys(&mut rs, &deploys, &late, None, "UTC");
    assert_eq!(state(&rs, "v1"), Some(State::RollingOut));
    assert_eq!(state(&rs, "v5"), Some(State::RollingOut));
}

#[test]
fn a_build_staged_under_another_name_counts_its_time_in_staging() {
    let b = |env: &str, build: &str, name: &str| ReleaseBuild {
        environment: env.into(),
        build: build.into(),
        name: name.into(),
        first_seen: 0,
    };
    let builds = [
        b(STAGING, "aaaa", "2026-11-01.1"),
        b(PRODUCTION, "aaaa", "2026-11-03.1"),
    ];
    let prod = [
        ("2026-11-03.1".to_owned(), 5_000),
        ("v2".to_owned(), 9_000),
        ("v3".to_owned(), 9_000),
    ];
    let staged: HashMap<String, i64> = [
        ("2026-11-01.1".to_owned(), 1_000),
        ("v2".to_owned(), 8_000),
        // Seen in staging only after production: not a promotion.
        ("v3".to_owned(), 9_500),
    ]
    .into();
    let s = staging(&prod, &staged, &builds);
    assert_eq!(s["2026-11-03.1"], (4_000, "2026-11-01.1".to_owned()));
    assert_eq!(s["v2"], (1_000, "v2".to_owned()));
    assert!(!s.contains_key("v3"));
}
