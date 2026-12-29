//! What the recorded deploys say of a release.

use openlens_meta::Meta;
use openlens_meta::deploys::{Deploy, RELEASE_SOURCE, Range};

/// The deploy hook gives a commit whole, and a deploy step often its start.
#[test]
fn a_release_does_not_start_after_its_own_commit_written_shorter() {
    let m = Meta::in_memory().unwrap();
    m.ensure_default_project(None).unwrap();
    for (at, commit) in [(10, "aaaaaaaaaa"), (20, "bbbbbbbbbb")] {
        let deploy = Deploy {
            environment: "production".into(),
            release: None,
            commit: Some(commit.into()),
            status: "succeeded".into(),
            at,
            source: "hook".into(),
        };
        m.record_deploy("default", &deploy, at).unwrap();
    }
    let before = |commit: Option<&str>| {
        let from = m.previous_commit("default", "production", commit);
        from.unwrap().unwrap()
    };
    assert_eq!(before(Some("bbbbbbb")), "aaaaaaaaaa");
    assert_eq!(before(Some("bbbbbbbbbbbbbb")), "aaaaaaaaaa");
    assert_eq!(before(Some("aaaaaaa")), "bbbbbbbbbb");
    assert_eq!(before(Some("ccccccc")), "bbbbbbbbbb");
    assert_eq!(before(None), "bbbbbbbbbb");
}

/// After a rollback, the deploy step records the release it went back to. Its
/// stored time does not move, and the next release starts from it all the
/// same (#1277, D-342).
#[test]
fn the_release_after_a_rollback_starts_from_the_one_that_is_back() {
    let m = Meta::in_memory().unwrap();
    m.ensure_default_project(None).unwrap();
    let record = |commit: &str, at: i64| {
        let deploy = Deploy {
            environment: "production".into(),
            release: Some(format!("v-{commit}")),
            commit: Some(commit.into()),
            status: "succeeded".into(),
            at,
            source: RELEASE_SOURCE.into(),
        };
        m.record_release("default", &deploy, &Range::default(), at)
            .unwrap()
    };
    let next = || {
        let from = m.previous_commit("default", "production", Some("ccccccc"));
        from.unwrap().unwrap()
    };
    record("aaaaaaa", 10);
    record("bbbbbbb", 20);
    assert_eq!(next(), "bbbbbbb");
    let back = record("aaaaaaa", 30);
    assert_eq!((back.duplicate, back.at), (true, 10));
    assert_eq!(next(), "aaaaaaa");
    record("bbbbbbb", 40);
    assert_eq!(next(), "bbbbbbb");
}
