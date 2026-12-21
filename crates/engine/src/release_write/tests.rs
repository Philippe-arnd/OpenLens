use super::*;

#[test]
fn our_block_in_a_release_body_is_replaced_not_repeated() {
    let once = splice("## What's new\n\n- export", "healthy");
    assert!(once.starts_with("## What's new"));
    let twice = splice(&once, "regressed");
    assert!(twice.contains("regressed") && !twice.contains("healthy"));
    assert_eq!(twice.matches(MARK_START).count(), 1);
    assert!(twice.contains("- export"));
}

#[test]
fn a_rate_limit_is_not_a_refusal() {
    assert!(refused(
        "GitHub answered 403: Resource not accessible by personal access token"
    ));
    assert!(!refused("GitHub answered 403: API rate limit exceeded"));
    assert!(transient("GitHub answered 403: API rate limit exceeded"));
    assert!(!transient("GitHub answered 422: No commit found for SHA"));
}

/// A solo project's verdict (#1002, D-160) is written, and says it is
/// judged on one person's sessions in the summary and the commit status;
/// a project with an audience writes the plain word.
#[test]
fn a_solo_verdict_is_written_with_its_confidence() {
    let judged = |audience| Judged {
        release: "v2".into(),
        previous: Some("v1".into()),
        verdict: Verdict::Healthy,
        audience,
        reasons: vec!["Nothing got worse than v1.".into()],
        new_errors: 0,
        age_hours: 3,
        sessions: 40,
        batch: Vec::new(),
        candidates: Vec::new(),
    };
    let solo = judged(crate::audience::Audience::Solo);
    assert!(summary(&solo, None).contains("solo confidence"));
    let (state, description) = status(&solo);
    assert_eq!(state, "success");
    assert!(description.contains("solo") && description.len() <= 140);
    let normal = judged(crate::audience::Audience::Normal);
    assert!(!summary(&normal, None).contains("solo"));
    assert!(!status(&normal).1.contains("solo"));
}

/// A regressed batch (#1031, D-162) is written with the releases judged
/// together, the candidates marked. OpenLens opens no issue (D-166).
#[test]
fn a_regressed_batch_names_its_candidates() {
    let judged = |release: &str| Judged {
        release: release.into(),
        previous: Some("the 7 days before".into()),
        verdict: Verdict::Regressed,
        audience: crate::audience::Audience::Normal,
        reasons: vec!["New error: TypeError: x (3 users, 5 times) (in v2)".into()],
        new_errors: 1,
        age_hours: 3,
        sessions: 40,
        batch: vec!["v1".into(), "v2".into(), "v3".into()],
        candidates: vec!["v2".into()],
    };
    let md = summary(&judged("v1"), None);
    assert!(md.contains("Judged with 3 releases"), "{md}");
    assert!(md.contains("v2 (candidate)") && md.contains("v3"), "{md}");
    let alone = Judged {
        batch: Vec::new(),
        candidates: Vec::new(),
        ..judged("v1")
    };
    assert!(!summary(&alone, None).contains("Judged with"));
}

/// An issue an earlier version filed for a release (`environment:release`).
fn filed(release: &str, n: u64) -> crate::commands::tickets::Ticket {
    let subject = format!("{ENVIRONMENT}:{release}");
    crate::commands::tickets::Ticket {
        fp: batch::fingerprint("p", &subject),
        kind: "release".into(),
        subject,
        title: "t".into(),
        metric: None,
        baseline: None,
        baseline_n: 0,
        target: None,
        up: true,
        created: "2026-12-01".into(),
        issue: Some((n, format!("https://github.com/o/r/issues/{n}"))),
        closed: None,
        shipped_in: None,
        outcome: None,
        flag: None,
        method: None,
        recorded: false,
    }
}

/// #1031: a release of a batch leaves the news that it no longer looks
/// regressed to the batch's last release only when its own issue is the
/// batch's; an issue of its own, filed before it was judged with others,
/// still gets the comment.
#[test]
fn a_batched_release_still_comments_on_its_own_issue() {
    let judged = |release: &str, batch: &[&str]| Judged {
        release: release.into(),
        previous: Some("the 7 days before".into()),
        verdict: Verdict::Regressed,
        audience: crate::audience::Audience::Normal,
        reasons: vec!["Error rate went up.".into()],
        new_errors: 0,
        age_hours: 3,
        sessions: 40,
        batch: batch.iter().map(|r| (*r).to_owned()).collect(),
        candidates: Vec::new(),
    };
    let all = ["v1", "v2", "v3"];
    let tickets = [filed("v3", 7), filed("v1", 5)];
    let v1 = judged("v1", &all);
    assert!(batch::is_batch_issue("p", &v1, 7, &tickets));
    assert!(!batch::is_batch_issue("p", &v1, 5, &tickets));
    // The last release comments on the batch's issue itself.
    assert!(!batch::is_batch_issue(
        "p",
        &judged("v3", &all),
        7,
        &tickets
    ));
}
