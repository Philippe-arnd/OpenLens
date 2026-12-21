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
        replays: Vec::new(),
        metric: None,
        batch: batch.iter().map(|r| (*r).to_owned()).collect(),
        candidates: Vec::new(),
    };
    let all = ["v1", "v2", "v3"];
    let mut theirs = issue_draft("p", &judged("v3", &all), &[], None).ticket;
    theirs.issue = Some((7, "https://github.com/o/r/issues/7".into()));
    let mut own = issue_draft("p", &judged("v1", &[]), &[], None).ticket;
    own.issue = Some((5, "https://github.com/o/r/issues/5".into()));
    let tickets = [theirs, own];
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
