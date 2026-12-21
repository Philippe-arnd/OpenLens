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
        replays: Vec::new(),
        metric: None,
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

/// A regressed batch (#1031, D-162) is one issue: every release of it
/// drafts the same fingerprint, under the batch's last release, and the
/// issue lists the releases judged together with the candidates marked.
#[test]
fn a_regressed_batch_drafts_one_issue_naming_its_candidates() {
    let judged = |release: &str| Judged {
        release: release.into(),
        previous: Some("the 7 days before".into()),
        verdict: Verdict::Regressed,
        audience: crate::audience::Audience::Normal,
        reasons: vec!["New error: TypeError: x (3 users, 5 times) (in v2)".into()],
        new_errors: 1,
        age_hours: 3,
        sessions: 40,
        replays: Vec::new(),
        metric: None,
        batch: vec!["v1".into(), "v2".into(), "v3".into()],
        candidates: vec!["v2".into()],
    };
    let (first, last) = (judged("v1"), judged("v3"));
    let (a, b) = (
        issue_draft("p", &first, &[], None),
        issue_draft("p", &last, &[], None),
    );
    assert_eq!(a.ticket.fp, b.ticket.fp, "one issue for the batch");
    assert!(a.markdown.contains("v2 (candidate)"), "{}", a.markdown);
    assert!(a.markdown.contains("v1") && a.markdown.contains("v3"));
    assert!(summary(&first, None).contains("Judged with 3 releases"));
    // Alone, a release keeps its own issue.
    let alone = Judged {
        batch: Vec::new(),
        candidates: Vec::new(),
        ..judged("v1")
    };
    assert_ne!(issue_draft("p", &alone, &[], None).ticket.fp, b.ticket.fp);
}
