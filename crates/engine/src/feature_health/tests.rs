#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::frictions::{Before, Trend};

/// A feature most people use, with nothing wrong and every signal read.
fn fine() -> Measures {
    Measures {
        use_: Use {
            users: 40,
            prev_users: 36,
            active: 50,
            prev_active: 50,
            success: Some((30, 28)),
        },
        errors: Errors {
            sessions: 200,
            with_errors: 0,
            prev_sessions: 180,
            prev_with_errors: 2,
        },
        struggle: Some(Struggle {
            seen: 60,
            touched: 3,
            touched_before: 3,
            ..Struggle::default()
        }),
        pages: vec![PageHealth {
            path: "/checkout".into(),
            events: 500,
            p75: Some(1200.0),
            samples: 100,
            rating: "good",
            ..PageHealth::default()
        }],
        speed: Some((1200.0, 100)),
        said: Some(Said {
            total: 12,
            rated: 10,
            mean: Some(4.2),
            latest: None,
        }),
        roles: Vec::new(),
        unread: Vec::new(),
        retiring: false,
    }
}

fn group(kind: Kind, sessions: usize, share: f64) -> Group {
    Group {
        kind,
        page: Some("/checkout/address".into()),
        page_note: None,
        element: Some("Continue".into()),
        feature: None,
        feature_from: None,
        sessions,
        users: sessions,
        moments: sessions,
        page_sessions: 60,
        share,
        before: Before {
            sessions: 0,
            share: Some(0.0),
        },
        trend: Trend::Up,
        examples: Vec::new(),
        score: 0.0,
    }
}

fn verdict(m: Measures) -> FeatureHealth {
    judge("checkout", "Checkout", "production", m)
}

#[test]
fn nothing_wrong_is_healthy_and_says_what_it_could_not_check() {
    let h = verdict(fine());
    assert_eq!(h.verdict, Verdict::Healthy);
    assert!(h.unchecked.is_empty(), "{:?}", h.unchecked);
    assert_eq!(h.signals.len(), 5);

    // Without recordings, speed or ratings it stays healthy, but says so
    // rather than reading as checked.
    let mut m = fine();
    m.struggle = None;
    m.speed = None;
    m.said = None;
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::Healthy);
    assert!(h.unchecked.len() >= 3, "{:?}", h.unchecked);
    assert!(h.signals.iter().filter(|s| !s.counts).count() >= 3);
}

#[test]
fn the_rules_apply_in_order() {
    // A solo audience proves nothing, even with errors everywhere.
    let mut m = fine();
    m.use_.active = MIN_ACTIVE - 1;
    m.errors.with_errors = m.errors.sessions;
    assert_eq!(verdict(m).verdict, Verdict::NotEnoughData);

    // Nobody used it: unused, whatever else.
    let mut m = fine();
    m.use_.users = 0;
    assert_eq!(verdict(m).verdict, Verdict::Unused);

    // A couple of people: too few to judge.
    let mut m = fine();
    m.use_.users = MIN_USERS - 1;
    assert_eq!(verdict(m).verdict, Verdict::NotEnoughData);

    // Its success stopped: broken, even if errors also make it painful.
    let mut m = fine();
    m.use_.success = Some((0, MIN_USERS));
    m.errors.with_errors = m.errors.sessions / 10;
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::Broken);
    assert!(h.reasons.len() >= 2, "{:?}", h.reasons);
}

/// #1080 (D-172): a retiring feature whose success stopped and whose use
/// fell is not broken and its drop is no warning; errors still count.
#[test]
fn a_retiring_feature_is_not_broken_by_its_expected_fall() {
    let mut m = fine();
    m.use_.success = Some((0, MIN_USERS));
    m.use_.users = 10;
    m.retiring = true;
    let h = verdict(m.clone());
    assert_eq!(h.verdict, Verdict::Healthy, "{:?}", h.reasons);
    assert_eq!(h.signals[0].tone, "muted", "{:?}", h.signals[0]);
    m.retiring = false;
    let h = verdict(m.clone());
    assert_eq!(h.verdict, Verdict::Broken);
    assert_eq!(h.signals[0].tone, "warn", "{:?}", h.signals[0]);
    // People who still use it should not hit failures.
    m.retiring = true;
    m.errors.with_errors = m.errors.sessions / 10;
    assert_eq!(verdict(m).verdict, Verdict::Painful);
}

#[test]
fn errors_on_its_pages_make_it_painful_then_broken() {
    let at = |share: f64| {
        let mut m = fine();
        m.errors.with_errors = (m.errors.sessions as f64 * share).round() as i64;
        verdict(m)
    };
    assert_eq!(at(PAINFUL_ERRORS / 2.0).verdict, Verdict::Healthy);
    let painful = at(0.33);
    assert_eq!(painful.verdict, Verdict::Painful);
    assert!(
        painful.summary.contains("one session in three"),
        "{}",
        painful.summary
    );
    assert_eq!(at(BROKEN_ERRORS).verdict, Verdict::Broken);

    // Too few sessions: no error rule, and said.
    let mut m = fine();
    m.errors = Errors {
        sessions: MIN_SESSIONS - 1,
        with_errors: MIN_SESSIONS - 1,
        ..Errors::default()
    };
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::Healthy);
    assert!(h.unchecked.iter().any(|u| u.starts_with("Errors")));
}

#[test]
fn a_wide_friction_a_poor_page_or_low_ratings_each_make_it_painful() {
    // A friction under the card thresholds, or a long pause, does not.
    let mut m = fine();
    if let Some(s) = m.struggle.as_mut() {
        s.groups = vec![
            group(Kind::DeadClick, frictions::CARD_SESSIONS - 1, 0.5),
            group(Kind::Idle, 40, 0.9),
        ];
    }
    assert_eq!(verdict(m).verdict, Verdict::Healthy);

    let mut m = fine();
    if let Some(s) = m.struggle.as_mut() {
        s.groups = vec![group(Kind::DeadClick, 34, 0.4)];
    }
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::Painful);
    assert!(
        h.reasons.iter().any(|r| r.contains("“Continue”")),
        "{:?}",
        h.reasons
    );

    let mut m = fine();
    m.pages[0].rating = "poor";
    m.pages[0].p75 = Some(6000.0);
    m.pages[0].cause = Some(slow_cause(
        Some("ttfb"),
        Some(("server", Some(1300.0))),
        None,
    ));
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::Painful);
    assert!(
        h.reasons.iter().any(|r| r.contains("server takes")),
        "{:?}",
        h.reasons
    );

    let mut m = fine();
    m.said = Some(Said {
        total: 8,
        rated: MIN_RATINGS,
        mean: Some(2.4),
        latest: None,
    });
    assert_eq!(verdict(m).verdict, Verdict::Painful);
    // Too few ratings: not a reason.
    let mut m = fine();
    m.said = Some(Said {
        total: 2,
        rated: MIN_RATINGS - 1,
        mean: Some(1.0),
        latest: None,
    });
    assert_eq!(verdict(m).verdict, Verdict::Healthy);
}

#[test]
fn slowness_is_explained_by_its_cause() {
    let server = slow_cause(Some("ttfb"), Some(("server", Some(1300.0))), None);
    assert!(server.sentence.contains("1.3 s"), "{}", server.sentence);
    // The first byte without its parts: said, never guessed.
    let late = slow_cause(Some("ttfb"), None, Some(900.0));
    assert_ne!(late.cause, server.cause);
    // Each LCP part points to a different cause.
    let causes: std::collections::BTreeSet<&str> = ["load_delay", "load_time", "render_delay"]
        .iter()
        .map(|p| slow_cause(Some(*p), None, None).cause)
        .collect();
    assert_eq!(causes.len(), 3);
    assert_eq!(slow_cause(None, None, None).cause, "unknown");
}

#[test]
fn a_measure_that_cannot_be_read_is_said_and_the_others_still_judge() {
    // Errors everywhere, but unread: never a verdict on them, never zero.
    let mut m = fine();
    m.errors.with_errors = m.errors.sessions;
    m.unread = vec![Unread::Errors, Unread::Speed, Unread::Roles];
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::Healthy, "{:?}", h.reasons);
    for x in [Unread::Errors, Unread::Speed, Unread::Roles] {
        assert!(h.unchecked.contains(&x.sentence().to_owned()), "{x:?}");
    }
    assert!(!h.unchecked.iter().any(|u| u.contains("too few page speed")));
    for label in ["Sessions with errors", "Speed"] {
        let s = h.signals.iter().find(|s| s.label == label).unwrap();
        assert_eq!((s.value.as_str(), s.change.as_str()), ("—", "Unavailable"));
        assert!(!s.counts);
    }
    assert_eq!(h.unread.len(), 3);

    // Without who used it, no verdict, and it says why.
    let mut m = fine();
    m.unread = vec![Unread::Adoption];
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::NotEnoughData);
    assert!(h.summary.contains("could not be read"), "{}", h.summary);
    assert_eq!(h.signals[0].change, "Unavailable");
}

#[test]
fn a_painful_group_ranked_below_the_list_still_counts_and_is_listed() {
    // Five small groups rank first; the wide one comes sixth.
    let mut groups: Vec<Group> = (0..MAX_GROUPS)
        .map(|_| group(Kind::DeadClick, 2, 0.5))
        .collect();
    groups.push(group(Kind::Rage, 8, 0.3));
    let mut m = fine();
    m.struggle = Some(Struggle {
        seen: 60,
        touched: 20,
        touched_before: 3,
        groups,
        ..Struggle::default()
    });
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::Painful, "{:?}", h.reasons);
    assert_eq!(h.frictions.len(), MAX_GROUPS);
    assert_eq!(h.frictions[MAX_GROUPS - 1].kind, Kind::Rage);
}

/// `n` events of feature `key` on `path` in `env`, an hour ago.
fn on(key: &str, path: &str, env: &str, n: usize) -> Vec<openlens_event::Event> {
    let ts = chrono::Utc::now() - chrono::Duration::hours(1);
    (0..n)
        .map(|i| openlens_event::Event {
            uuid: format!("{env}-{path}-{i}"),
            project: "p".into(),
            event: "$pageview".into(),
            distinct_id: format!("u{i}"),
            session_id: Some(format!("s{i}")),
            timestamp: ts,
            received_at: ts,
            url: None,
            path: Some(path.into()),
            feature: Some(key.into()),
            role: None,
            account: None,
            plan: None,
            environment: env.into(),
            release: None,
            flags: None,
            properties: "{}".into(),
        })
        .collect()
}

#[tokio::test]
async fn its_pages_are_read_in_its_environment_or_in_every_one() {
    use openlens_storage::{FlushPolicy, Writer};
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut all = on("export", "/export", "staging", 4);
    all.extend(on("export", "/export/csv", "production", 2));
    w.append(&all).unwrap();
    w.flush().unwrap();
    let q = openlens_query::QueryEngine::new(dir.path(), openlens_query::Limits::default());
    let f = crate::Filters::default();
    let paths = |p: Vec<(String, i64)>| p.into_iter().map(|(x, _)| x).collect::<Vec<_>>();
    // Production only: the staging page is not its page there.
    let prod = read::pages(&q, "p", "events", &f, "export", false)
        .await
        .unwrap();
    assert_eq!(paths(prod), ["/export/csv"]);
    // Every environment, as `frictions.list` without one counts them.
    let every = read::pages(&q, "p", "events", &f, "export", true)
        .await
        .unwrap();
    assert_eq!(paths(every), ["/export", "/export/csv"]);
}
