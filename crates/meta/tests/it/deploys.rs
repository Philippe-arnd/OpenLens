//! What the recorded deploys say of a release.

use openlens_meta::Meta;
use openlens_meta::deploys::Deploy;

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
