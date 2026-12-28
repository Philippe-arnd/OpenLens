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
            uses: 400,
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
        completion: None,
        targets: openlens_featuremap::Targets::default(),
        mood: None,
        ai: None,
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
    m.use_.uses = 0;
    assert_eq!(verdict(m).verdict, Verdict::Unused);

    // Only visitors used it (#1167): in use, with no user to judge it on.
    let mut m = fine();
    m.use_.users = 0;
    let h = verdict(m);
    assert_eq!(h.verdict, Verdict::NotEnoughData);
    assert!(h.summary.starts_with("Only visitors"), "{}", h.summary);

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

/// #1078 (D-173): the targets of `m`'s feature.
fn with(mut m: Measures, t: openlens_featuremap::Targets) -> Measures {
    m.targets = t;
    m
}

fn no_targets() -> openlens_featuremap::Targets {
    openlens_featuremap::Targets::default()
}

/// The check of `measure`.
fn state<'a>(h: &'a FeatureHealth, measure: &str) -> &'a TargetCheck {
    h.targets
        .iter()
        .find(|c| c.measure == measure)
        .unwrap_or_else(|| panic!("no {measure} in {:?}", h.targets))
}

#[test]
fn completion_under_its_target_is_used_but_painful_and_named() {
    let mut m = fine();
    m.completion = Some(Completion {
        sessions: 100,
        completed: 60,
        ..Completion::default()
    });
    let h = verdict(with(
        m.clone(),
        openlens_featuremap::Targets {
            completion: Some(0.8),
            ..no_targets()
        },
    ));
    assert_eq!(h.verdict, Verdict::Painful);
    assert_eq!(state(&h, "completion").state, targets::MISSED);
    assert!(
        h.reasons.iter().any(|r| r
            == "60% of the sessions that used it completed its task, under its target of 80% (60 of 100, last 30 days)."),
        "{:?}",
        h.reasons
    );
    assert!(
        h.summary
            .contains("only 60% of its sessions complete its task"),
        "{}",
        h.summary
    );

    // Met: healthy, and the summary says so.
    let h = verdict(with(
        m,
        openlens_featuremap::Targets {
            completion: Some(0.6),
            ..no_targets()
        },
    ));
    assert_eq!(h.verdict, Verdict::Healthy, "{:?}", h.reasons);
    assert_eq!(state(&h, "completion").state, targets::MET);
    assert!(h.summary.contains("it meets its target"), "{}", h.summary);
}

#[test]
fn a_target_on_too_small_a_sample_is_unchecked_never_met() {
    let mut m = fine();
    m.completion = Some(Completion {
        sessions: MIN_SESSIONS - 4,
        completed: MIN_SESSIONS - 4,
        ..Completion::default()
    });
    m.said = Some(Said {
        total: 3,
        rated: 3,
        mean: Some(2.0),
        latest: None,
    });
    let h = verdict(with(
        m,
        openlens_featuremap::Targets {
            completion: Some(0.8),
            rating: Some(4.0),
            ..no_targets()
        },
    ));
    assert_eq!(h.verdict, Verdict::Healthy, "{:?}", h.reasons);
    assert_eq!(state(&h, "completion").state, targets::UNCHECKED);
    assert_eq!(state(&h, "rating").state, targets::UNCHECKED);
    assert!(
        h.unchecked.iter().any(|u| u
            == "Task completion target (80%): only 6 sessions used it in the last 30 days, 10 are needed."),
        "{:?}",
        h.unchecked
    );
    assert!(
        h.unchecked
            .iter()
            .any(|u| u.starts_with("Mean rating target (4.0 / 5): only 3 ratings")),
        "{:?}",
        h.unchecked
    );
    // The rating target replaced the generic line, not added to it.
    assert!(!h.unchecked.iter().any(|u| u.starts_with("Feedback")));
    assert!(!h.summary.contains("meets"), "{}", h.summary);

    // Too few people: nothing is judged, no draft either.
    let mut m = fine();
    m.use_.active = MIN_ACTIVE - 1;
    let h = verdict(with(
        m,
        openlens_featuremap::Targets {
            error_free_sessions: Some(0.99),
            ..no_targets()
        },
    ));
    assert_eq!(h.verdict, Verdict::NotEnoughData);
    assert_eq!(state(&h, "error_free_sessions").state, targets::UNCHECKED);
    assert!(h.target_drafts.is_empty());
}

#[test]
fn a_target_replaces_only_the_rule_it_matches() {
    let errors = |with_errors: i64, target: f64| {
        let mut m = fine();
        m.errors.with_errors = with_errors;
        verdict(with(
            m,
            openlens_featuremap::Targets {
                error_free_sessions: Some(target),
                ..no_targets()
            },
        ))
    };
    // Looser than the fixed rule: 6% of sessions with an error is fine
    // for a feature held to 90% without one.
    let h = errors(12, 0.9);
    assert_eq!(h.verdict, Verdict::Healthy, "{:?}", h.reasons);
    assert_ne!(h.signals[1].tone, "bad");
    // Stricter: 2% is painful for one held to 99%, and the reason says so.
    let h = errors(4, 0.99);
    assert_eq!(h.verdict, Verdict::Painful);
    assert_eq!(h.signals[1].tone, "bad");
    assert!(
        h.reasons[0].ends_with("; its target is 99% of sessions without an error."),
        "{:?}",
        h.reasons
    );
    // Half of the sessions with an error is still broken, whatever the
    // target: no target hides a broken feature.
    assert_eq!(errors(110, 0.4).verdict, Verdict::Broken);

    // A stopped success event too, with every target met.
    let mut m = fine();
    m.use_.success = Some((0, MIN_USERS));
    let h = verdict(with(
        m,
        openlens_featuremap::Targets {
            error_free_sessions: Some(0.9),
            rating: Some(4.0),
            ..no_targets()
        },
    ));
    assert_eq!(h.verdict, Verdict::Broken);
    assert!(h.targets.iter().all(|c| c.state == targets::MET));

    // A rating target replaces the under-3 rule.
    let h = verdict(with(
        fine(),
        openlens_featuremap::Targets {
            rating: Some(4.5),
            ..no_targets()
        },
    ));
    assert_eq!(h.verdict, Verdict::Painful);
    assert!(
        h.reasons
            .iter()
            .any(|r| r == "Users rate it 4.2 out of 5, under its target of 4.5 / 5 (10 ratings, last 30 days)."),
        "{:?}",
        h.reasons
    );
    assert_eq!(h.signals[4].tone, "bad");
}

#[test]
fn speed_targets_are_judged_page_by_page() {
    let mut m = fine();
    m.pages.push(PageHealth {
        path: "/checkout/pay".into(),
        events: 100,
        p75: Some(2600.0),
        samples: 20,
        rating: "needs-improvement",
        inp_p75: Some(350.0),
        inp_samples: 30,
        ..PageHealth::default()
    });
    let lcp = openlens_featuremap::Targets {
        lcp_p75_ms: Some(2500.0),
        ..no_targets()
    };
    // The fixed rule only flags a poor page; the target flags this one.
    assert_eq!(verdict(m.clone()).verdict, Verdict::Healthy);
    let h = verdict(with(m.clone(), lcp));
    assert_eq!(h.verdict, Verdict::Painful);
    let c = state(&h, "lcp_p75_ms");
    assert_eq!(
        (c.state, c.page.as_deref(), c.sample),
        (targets::MISSED, Some("/checkout/pay"), 20)
    );
    assert!(
        h.reasons.iter().any(|r| r
            == "On /checkout/pay, one visit in four waits 2.6 s or more for the main content, above its target of 2.5 s (last 30 days)."),
        "{:?}",
        h.reasons
    );
    assert_eq!(h.signals[3].change, "Over target");

    // A page with too few measurements does not miss it.
    m.pages[1].samples = crate::insights::MIN_GROUP - 1;
    let h = verdict(with(m.clone(), lcp));
    assert_eq!(h.verdict, Verdict::Healthy, "{:?}", h.reasons);
    assert_eq!(state(&h, "lcp_p75_ms").page.as_deref(), Some("/checkout"));
    assert_eq!(h.signals[3].change, "On target");

    // The response to a click is an added check.
    let h = verdict(with(
        m,
        openlens_featuremap::Targets {
            inp_p75_ms: Some(200.0),
            ..no_targets()
        },
    ));
    assert_eq!(h.verdict, Verdict::Painful);
    assert!(
        h.reasons.iter().any(|r| r
            == "On /checkout/pay, one click in four waits 350 ms or more for the page to respond, above its target of 200 ms (last 30 days)."),
        "{:?}",
        h.reasons
    );
}

#[test]
fn drafts_hold_it_to_its_last_days_and_never_lower_a_bar() {
    let mut m = fine();
    m.completion = Some(Completion {
        sessions: 150,
        completed: 120,
        ..Completion::default()
    });
    m.pages[0].inp_p75 = Some(180.0);
    m.pages[0].inp_samples = 40;
    let d = verdict(m.clone()).target_drafts;
    // 120 of 150: the Wilson lower bound is 72.9%; 200 of 200 without an
    // error: 98.1%.
    assert_eq!(d.completion, Some(0.72));
    assert_eq!(d.error_free_sessions, Some(0.98));
    assert_eq!(d.lcp_p75_ms, Some(1200.0));
    assert_eq!(d.inp_p75_ms, Some(200.0));
    assert_eq!(d.rating, Some(4.0));

    // A draft is offered only when stricter than the bar it has today.
    let t = openlens_featuremap::Targets {
        completion: Some(0.75),
        error_free_sessions: Some(0.99),
        lcp_p75_ms: Some(1000.0),
        inp_p75_ms: Some(300.0),
        rating: Some(3.5),
    };
    let d = verdict(with(m.clone(), t)).target_drafts;
    assert_eq!(d.completion, None);
    assert_eq!(d.error_free_sessions, None);
    assert_eq!(d.lcp_p75_ms, None);
    assert_eq!(d.inp_p75_ms, Some(200.0));
    assert_eq!(d.rating, Some(4.0));

    // Nor where the fixed rule already flags it: a poor page, a share of
    // errors that is painful, a rating under 3.
    m.pages[0].p75 = Some(5000.0);
    m.pages[0].rating = "poor";
    m.errors.with_errors = 20;
    m.said = Some(Said {
        total: 10,
        rated: 10,
        mean: Some(2.6),
        latest: None,
    });
    let d = verdict(m).target_drafts;
    assert_eq!(
        (d.lcp_p75_ms, d.error_free_sessions, d.rating),
        (None, None, None)
    );
}

#[test]
fn how_people_feel_is_a_sixth_signal_that_never_changes_the_verdict() {
    // #1120: unhappy answers on its pages are said, never judged (#1084,
    // question 6).
    use crate::mood_score::{Answers, MoodScore};
    let unhappy = Answers {
        levels: [20, 5, 5],
        shown: 60,
    };
    let h = verdict(Measures {
        mood: MoodScore::of(unhappy, Answers::default()),
        ..fine()
    });
    assert_eq!(h.verdict, verdict(fine()).verdict);
    assert_eq!(verdict(fine()).signals.len(), 5);
    assert_eq!(h.signals.len(), 6);
    let s = &h.signals[5];
    assert_eq!(
        (s.label, s.value.as_str(), s.tone, s.counts),
        ("How people feel", "−50", "warn", false),
        "{s:?}"
    );
    assert!(s.detail.starts_with("Range −"), "{s:?}");
    assert_eq!(h.measures.mood.as_ref().map(|x| x.answers), Some(30));
    // Too few answers: said, with what it still needs.
    let mut few = verdict(Measures {
        mood: MoodScore::of(
            Answers {
                levels: [1, 1, 1],
                shown: 9,
            },
            Answers::default(),
        ),
        ..fine()
    });
    let s = few.signals.pop().unwrap();
    assert_eq!(
        (s.value.as_str(), s.change.as_str()),
        ("—", "Not enough answers")
    );
    assert!(s.detail.starts_with("3 of the 10 needed"), "{s:?}");
}
