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

fn found(conclusion: &str, version: i64) -> Found {
    let mut f = crate::findings::tests::on_release("v2", conclusion, Some("Watch @admin"));
    f.versions_count = version;
    Found::of(&f)
}

/// A repository may be public: a person's name stays in OpenLens.
#[test]
fn github_never_gets_a_persons_name() {
    let mut f = crate::findings::tests::on_release("v2", "regressed", None);
    f.latest.author = "Ana Lima".into();
    let md = summary(&Found::of(&f), None);
    assert!(
        md.contains("by a team member") && !md.contains("Ana"),
        "{md}"
    );
}

/// #1145: the status follows the author's conclusion, names them, and is
/// neither green nor red when they were not.
#[test]
fn the_status_says_what_the_author_concluded() {
    for (conclusion, state) in [
        ("healthy", "success"),
        ("regressed", "failure"),
        ("mixed", "pending"),
        ("not_enough_evidence", "pending"),
    ] {
        let (s, description) = status(&found(conclusion, 1));
        assert_eq!(s, state, "{conclusion}");
        assert!(description.contains("by agent"), "{description}");
        assert!(description.chars().count() <= 140);
    }
    let md = summary(&found("not_enough_evidence", 1), None);
    assert!(md.contains("not enough evidence") && md.contains("by agent"));
    assert!(md.contains("Next:") && !md.contains("@admin"), "{md}");
}

/// A revision is another key; the word alone, as earlier versions stored
/// it, is read too.
#[test]
fn a_revision_is_written_again_and_an_old_row_is_read() {
    let (first, second) = (found("healthy", 1).key(), found("healthy", 2).key());
    assert_ne!(first, second);
    assert_eq!((word(&first), word("regressed")), ("healthy", "regressed"));
    let old = ReleaseWrite {
        issue: Some((5, String::new())),
        issue_verdict: Some("regressed".into()),
        ..ReleaseWrite::default()
    };
    assert!(issue_todo(&old, &first), "told once that it is healthy");
    assert!(!issue_todo(&old, &found("mixed", 2).key()));
}
