//! Release lifecycle (#500, D-049) on stored events: a rollback in
//! production, and the time a release spent in staging first.

use super::*;
use openlens_engine::releases::{State, releases};
use openlens_meta::releases::ReleaseBuild;

fn ev(n: usize, env: &str, release: &str, user: usize, days_ago: i64) -> Event {
    let ts = Utc::now() - Duration::days(days_ago);
    Event {
        uuid: format!("r-{n}"),
        project: "p".into(),
        event: "$pageview".into(),
        distinct_id: format!("u{user}"),
        session_id: None,
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: env.into(),
        release: Some(release.into()),
        flags: None,
        properties: "{}".into(),
    }
}

#[tokio::test]
async fn a_rollback_and_a_promotion_are_read_from_the_traffic() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut evs = Vec::new();
    let mut add = |env: &str, release: &str, users: std::ops::Range<usize>, days_ago: i64| {
        for u in users {
            let n = evs.len();
            evs.push(ev(n, env, release, u, days_ago));
        }
    };
    // Production: v1, then v2 takes most of the traffic, then v1 is back.
    add("production", "v1", 0..10, 8);
    add("production", "v1", 0..2, 5);
    add("production", "v2", 2..10, 5);
    add("production", "v1", 0..10, 2);
    // The same build was in staging first, under its automatic name, then
    // under its explicit one.
    add("staging", "2026-01-01.1", 50..52, 7);
    add("staging", "v2", 50..52, 6);
    // Bots are not releases.
    add("bot", "v9", 90..95, 2);
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let build = |env: &str, name: &str| ReleaseBuild {
        environment: env.into(),
        build: "aaaa1111".into(),
        name: name.into(),
        first_seen: 0,
    };
    let builds = [build("staging", "2026-01-01.1"), build("production", "v2")];
    let r = releases(&q, "p", "UTC", None, &builds, &[]).await.unwrap();
    let find = |env: &str, rel: &str| {
        r.releases
            .iter()
            .find(|x| x.environment == env && x.release == rel)
            .unwrap()
    };
    assert_eq!(find("production", "v2").state, State::RolledBack);
    assert_eq!(find("production", "v1").state, State::Live);
    assert!(find("production", "v1").users > find("production", "v2").users);
    // Its time in staging starts at the build's first staging event.
    let v2 = find("production", "v2");
    assert_eq!(v2.staged_as.as_deref(), Some("2026-01-01.1"));
    assert!(v2.staging_secs.unwrap() > 24 * 3600);
    assert!(find("production", "v1").staging_secs.is_none());
    assert!(r.releases.iter().all(|x| x.environment != "bot"));
    assert_eq!(r.releases[0].environment, "production", "production first");
    // One environment only.
    let staging = releases(&q, "p", "UTC", Some("staging"), &builds, &[])
        .await
        .unwrap();
    assert!(!staging.releases.is_empty());
    assert!(staging.releases.iter().all(|x| x.environment == "staging"));
}

/// Anyone can send release names with the public key (#1227, D-315): they
/// push neither the releases people came with out of the list, nor the days
/// before them out of the shares.
#[tokio::test]
async fn made_up_release_names_do_not_push_the_real_ones_out() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    // One person each, more names than the list and one read of days hold.
    let mut evs: Vec<Event> = (0..10_100)
        .map(|n| {
            let mut e = ev(n, "production", &format!("made-up-{n}"), 1_000 + n, 0);
            e.timestamp -= Duration::hours(1);
            e
        })
        .collect();
    for (release, users, days_ago) in [("v1", 0..3, 5), ("v2", 0..3, 3), ("v3", 0..1, 0)] {
        for u in users {
            evs.push(ev(evs.len(), "production", release, u, days_ago));
        }
    }
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let r = releases(&q, "p", "UTC", None, &[], &[]).await.unwrap();
    assert!(r.releases.len() <= 500);
    let find = |rel: &str| r.releases.iter().find(|x| x.release == rel);
    // Those with the most people, though the made-up names came later.
    assert_eq!(find("v1").unwrap().users, 3);
    assert_eq!(find("v1").unwrap().state, State::Superseded);
    assert!(find("v2").is_some());
    // One person so far, but the latest of all.
    assert!(find("v3").is_some());
    // Every day is there, with its real releases.
    assert_eq!(r.read_from, None);
    assert_eq!(r.kept_per_day, Some(100));
    let days = &r.daily["production"];
    for release in ["v1", "v2", "v3"] {
        assert!(days.iter().any(|d| d.release == release), "{release}");
    }
}

/// When a day has more releases than are kept, an environment few people come
/// to keeps its own (#1277, D-343): staging has no more people in a day than
/// any of the other releases of production.
#[tokio::test]
async fn a_small_environment_keeps_its_releases_among_many() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut evs: Vec<Event> = Vec::new();
    for n in 0..5_100 {
        for user in 0..2 {
            evs.push(ev(evs.len(), "production", &format!("r-{n}"), user, 1));
        }
        evs.push(ev(evs.len(), "production", &format!("r-{n}"), 0, 2));
    }
    evs.push(ev(evs.len(), "staging", "next", 9, 1));
    evs.push(ev(evs.len(), "staging", "next", 9, 2));
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let traffic = openlens_engine::releases::traffic(&q, "p", "UTC", None)
        .await
        .unwrap();
    let r = traffic.releases(&[], &[]);
    assert_eq!((r.read_from.as_deref(), r.kept_per_day), (None, Some(100)));
    assert_eq!(r.daily["staging"].len(), 2);
    assert_eq!(r.daily["production"].len(), 2 * 99);
}
