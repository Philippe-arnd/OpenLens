#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::frictions::Before;

/// A feature most people use, with nothing wrong and every signal read.
fn fine() -> Measures {
    Measures {
        use_: Use {
            users: 40,
            prev_users: 36,
            active: 50,
            prev_active: 50,
            share: Some(0.8),
            prev_share: Some(0.72),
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
        performance: None,
        said: Some(Said {
            total: 12,
            texts: 0,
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
            page_sessions: 90,
        },
        difference: Some(0.2),
        interval: Some((0.1, 0.3)),
        p: Some(0.001),
        examples: Vec::new(),
    }
}

fn health(m: Measures) -> FeatureHealth {
    describe("checkout", "Checkout", "production", m)
}

#[test]
fn the_summary_and_facts_are_numbers_with_what_was_not_read() {
    let h = health(fine());
    assert_eq!(
        h.summary,
        "40 of 50 active people used it in the last 30 days (80%)."
    );
    assert!(h.missed.is_empty(), "{:?}", h.missed);
    assert!(h.unchecked.is_empty(), "{:?}", h.unchecked);
    assert_eq!(h.signals.len(), 5);
    assert!(
        h.facts
            .iter()
            .any(|f| f.starts_with("30 people reached its success event")),
        "{:?}",
        h.facts
    );

    // Without recordings, speed or ratings, it says so rather than
    // reading as checked.
    let mut m = fine();
    m.struggle = None;
    m.speed = None;
    m.said = None;
    let h = health(m);
    assert!(h.unchecked.len() >= 3, "{:?}", h.unchecked);
}

/// #1147 (D-215): whatever the numbers, no state is concluded from them.
#[test]
fn errors_a_stopped_event_or_one_person_are_measures_not_a_state() {
    let mut m = fine();
    m.use_.success = Some((0, 28));
    m.errors.with_errors = 66;
    m.said = Some(Said {
        total: 2,
        texts: 0,
        rated: 1,
        mean: Some(1.0),
        latest: None,
    });
    let h = health(m);
    assert!(
        h.facts.iter().any(|f| f
            == "33% of the sessions that used it hit an error on its pages (66 of 200, last 30 days; 1.1% in the 30 days before)."),
        "{:?}",
        h.facts
    );
    assert!(
        h.facts
            .iter()
            .any(|f| f.starts_with("0 people reached its success event")),
        "{:?}",
        h.facts
    );
    assert!(
        h.facts.iter().any(|f| f.contains("(1 rating, ")),
        "the sample goes with the mean: {:?}",
        h.facts
    );
    // No target: no colour on its errors nor its ratings.
    for label in ["Used by", "Sessions with errors", "Feedback"] {
        let s = h.signals.iter().find(|s| s.label == label).unwrap();
        assert_eq!(s.tone, "muted", "{s:?}");
    }
    let json = serde_json::to_string(&h).unwrap().to_lowercase();
    for word in ["painful", "broken", "at risk", "verdict"] {
        assert!(!json.contains(word), "{word}: {json}");
    }

    // One person of one: the numbers, whatever the audience.
    let mut m = fine();
    m.use_ = Use {
        users: 1,
        active: 1,
        share: Some(1.0),
        ..Use::default()
    };
    let h = health(m);
    assert!(
        h.summary.starts_with("1 of 1 active person "),
        "{}",
        h.summary
    );

    // Only visitors used it (#1167): in use, by no user.
    let mut m = fine();
    m.use_.users = 0;
    let h = health(m);
    assert!(h.summary.starts_with("Only visitors"), "{}", h.summary);

    // Nobody used it: a fact, with the map's stage (#1080, D-172).
    let mut m = fine();
    m.use_.users = 0;
    m.use_.uses = 0;
    assert_eq!(
        health(m.clone()).summary,
        "Nobody used it in the last 30 days."
    );
    m.retiring = true;
    assert!(health(m).summary.contains("the map says it is retiring"));
}

#[test]
fn a_poor_page_says_its_cause_and_keeps_the_public_rating() {
    let mut m = fine();
    m.pages[0].rating = "poor";
    m.pages[0].p75 = Some(6000.0);
    m.pages[0].cause = Some(slow_cause(
        Some("ttfb"),
        Some(("server", Some(1300.0))),
        None,
    ));
    m.speed = Some((6000.0, 100));
    let h = health(m);
    assert!(
        h.facts.iter().any(|r| r.contains("server takes")),
        "{:?}",
        h.facts
    );
    assert_eq!(
        (h.signals[3].change.as_str(), h.signals[3].tone),
        ("Poor", "bad")
    );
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
fn a_measure_that_cannot_be_read_is_said_and_never_reads_as_zero() {
    let mut m = fine();
    m.errors.with_errors = m.errors.sessions;
    m.unread = vec![Unread::Errors, Unread::Speed, Unread::Roles];
    let h = health(m);
    for x in [Unread::Errors, Unread::Speed, Unread::Roles] {
        assert!(h.unchecked.contains(&x.sentence().to_owned()), "{x:?}");
    }
    assert!(!h.unchecked.iter().any(|u| u.contains("no page speed")));
    assert!(!h.facts.iter().any(|f| f.contains("hit an error")));
    for label in ["Sessions with errors", "Speed"] {
        let s = h.signals.iter().find(|s| s.label == label).unwrap();
        assert_eq!((s.value.as_str(), s.change.as_str()), ("—", "Unavailable"));
    }
    assert_eq!(h.unread.len(), 3);

    // Without who used it, the summary says why.
    let mut m = fine();
    m.unread = vec![Unread::Adoption];
    let h = health(m);
    assert!(h.summary.contains("could not be read"), "{}", h.summary);
    assert_eq!(h.signals[0].change, "Unavailable");
}

#[test]
fn the_groups_listed_are_the_first_ones_and_the_first_is_a_fact() {
    let mut m = fine();
    m.struggle = Some(Struggle {
        seen: 60,
        touched: 20,
        touched_before: 3,
        groups: (0..=MAX_GROUPS)
            .map(|i| group(Kind::DeadClick, 20 - i, 0.5))
            .collect(),
        ..Struggle::default()
    });
    let h = health(m);
    assert_eq!(h.frictions.len(), MAX_GROUPS);
    assert_eq!(h.frictions[0].sessions, 20);
    assert!(
        h.facts
            .iter()
            .any(|f| f.contains("“Continue”") && f.contains("20 sessions recorded")),
        "{:?}",
        h.facts
    );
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
fn a_missed_target_is_said_with_its_value_and_its_sample() {
    let mut m = fine();
    m.completion = Some(Completion {
        sessions: 100,
        completed: 60,
        ..Completion::default()
    });
    let held_to = |completion: f64| {
        health(with(
            m.clone(),
            openlens_featuremap::Targets {
                completion: Some(completion),
                ..no_targets()
            },
        ))
    };
    let h = held_to(0.8);
    let c = state(&h, "completion");
    assert_eq!(
        (c.state, c.value, c.sample),
        (targets::MISSED, Some(0.6), 100)
    );
    let (lo, hi) = c.interval.unwrap();
    assert!(lo < 0.6 && 0.6 < hi, "{c:?}");
    assert_eq!(
        h.missed,
        [
            "60% of the sessions that used it completed its task, under its target of 80% (60 of 100, last 30 days)."
        ]
    );
    assert!(
        h.summary.ends_with("; it misses its target."),
        "{}",
        h.summary
    );

    let h = held_to(0.6);
    assert_eq!(state(&h, "completion").state, targets::MET);
    assert!(h.missed.is_empty());
    assert!(
        h.summary.ends_with("; it meets its target."),
        "{}",
        h.summary
    );
}

#[test]
fn a_target_is_checked_from_the_first_value_and_not_without_one() {
    // Six sessions: compared, with a wide interval beside the value.
    let mut m = fine();
    m.completion = Some(Completion {
        sessions: 6,
        completed: 3,
        ..Completion::default()
    });
    m.said = Some(Said {
        total: 3,
        texts: 0,
        rated: 0,
        mean: None,
        latest: None,
    });
    let t = openlens_featuremap::Targets {
        completion: Some(0.8),
        rating: Some(4.0),
        ..no_targets()
    };
    let h = health(with(m.clone(), t));
    let c = state(&h, "completion");
    assert_eq!((c.state, c.sample), (targets::MISSED, 6));
    let (lo, hi) = c.interval.unwrap();
    assert!(hi - lo > 0.4, "{c:?}");
    // No rating at all: not checked, never met.
    assert_eq!(state(&h, "rating").state, targets::UNCHECKED);
    assert!(
        h.unchecked
            .iter()
            .any(|u| u == "Mean rating target (4.0 / 5): no rating in the last 30 days."),
        "{:?}",
        h.unchecked
    );
    // The rating target replaced the generic line, not added to it.
    assert!(!h.unchecked.iter().any(|u| u.starts_with("Feedback")));
    assert!(
        h.summary
            .ends_with("; 0 of its 2 targets met, 1 missed, 1 not checked."),
        "{}",
        h.summary
    );

    // No session: nothing to compare.
    m.completion = Some(Completion::default());
    let h = health(with(m, t));
    assert_eq!(state(&h, "completion").state, targets::UNCHECKED);
}

#[test]
fn a_target_colours_its_own_measure_only() {
    let errors = |with_errors: i64, target: f64| {
        let mut m = fine();
        m.errors.with_errors = with_errors;
        health(with(
            m,
            openlens_featuremap::Targets {
                error_free_sessions: Some(target),
                ..no_targets()
            },
        ))
    };
    assert_eq!(errors(12, 0.9).signals[1].tone, "good");
    let h = errors(4, 0.99);
    assert_eq!(h.signals[1].tone, "bad");
    assert_eq!(h.signals[4].tone, "muted");
    assert_eq!(h.missed.len(), 1);

    let h = health(with(
        fine(),
        openlens_featuremap::Targets {
            rating: Some(4.5),
            ..no_targets()
        },
    ));
    assert_eq!(
        h.missed,
        ["Users rate it 4.2 out of 5, under its target of 4.5 / 5 (10 rated, last 30 days)."]
    );
    assert_eq!(h.signals[4].tone, "bad");
}

#[test]
fn speed_targets_are_checked_page_by_page() {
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
    let h = health(with(m.clone(), lcp));
    let c = state(&h, "lcp_p75_ms");
    assert_eq!(
        (c.state, c.page.as_deref(), c.sample),
        (targets::MISSED, Some("/checkout/pay"), 20)
    );
    assert_eq!(
        h.missed,
        [
            "On /checkout/pay, one visit in four waits 2.6 s or more for the main content, above its target of 2.5 s (20 measured, last 30 days)."
        ]
    );
    assert_eq!(h.signals[3].change, "Over target");

    // Under it everywhere: met, judged on the slowest page.
    m.pages[1].p75 = Some(2400.0);
    let h = health(with(m.clone(), lcp));
    assert_eq!(
        state(&h, "lcp_p75_ms").page.as_deref(),
        Some("/checkout/pay")
    );
    assert_eq!(h.signals[3].change, "On target");

    // The response to a click is its own check.
    let h = health(with(
        m,
        openlens_featuremap::Targets {
            inp_p75_ms: Some(200.0),
            ..no_targets()
        },
    ));
    assert_eq!(
        h.missed,
        [
            "On /checkout/pay, one click in four waits 350 ms or more for the page to respond, above its target of 200 ms (30 measured, last 30 days)."
        ]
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
    let d = health(m.clone()).target_drafts;
    // 120 of 150: the Wilson lower bound is 72.9%; 200 of 200 without an
    // error: 98.1%.
    assert_eq!(d.completion, Some(0.72));
    assert_eq!(d.error_free_sessions, Some(0.98));
    assert_eq!(d.lcp_p75_ms, Some(1200.0));
    assert_eq!(d.inp_p75_ms, Some(200.0));
    assert_eq!(d.rating, Some(4.0));

    // A draft is offered only when stricter than the target it has.
    let t = openlens_featuremap::Targets {
        completion: Some(0.75),
        error_free_sessions: Some(0.99),
        lcp_p75_ms: Some(1000.0),
        inp_p75_ms: Some(300.0),
        rating: Some(3.5),
    };
    let d = health(with(m, t)).target_drafts;
    assert_eq!(d.completion, None);
    assert_eq!(d.error_free_sessions, None);
    assert_eq!(d.lcp_p75_ms, None);
    assert_eq!(d.inp_p75_ms, Some(200.0));
    assert_eq!(d.rating, Some(4.0));
}

#[test]
fn how_people_feel_is_a_sixth_signal_with_its_range() {
    // #1120, #1147: the score and its range, whatever the answers.
    use crate::mood_score::{Answers, MoodScore};
    let felt = |levels, shown| {
        health(Measures {
            mood: MoodScore::of(Answers { levels, shown }, Answers::default()),
            ..fine()
        })
    };
    let h = felt([20, 5, 5], 60);
    assert_eq!(h.signals.len(), 6);
    let s = &h.signals[5];
    assert_eq!(
        (s.label, s.value.as_str(), s.tone),
        ("How people feel", "−50", "muted"),
        "{s:?}"
    );
    assert!(s.detail.starts_with("Range −"), "{s:?}");
    assert_eq!(h.measures.mood.as_ref().map(|x| x.answers), Some(30));
    let few = felt([1, 1, 1], 9);
    let s = &few.signals[5];
    assert_ne!(s.value, "—", "{s:?}");
    assert!(s.detail.ends_with("3 answers"), "{s:?}");
}

/// Without its pages, neither their errors nor their speed is known: its
/// targets are not checked, and none is drafted from what was not read.
#[test]
fn without_its_pages_its_errors_and_its_speed_are_not_checked() {
    let mut m = fine();
    m.targets.error_free_sessions = Some(0.9);
    m.targets.lcp_p75_ms = Some(2500.0);
    m.errors = Errors {
        sessions: 1000,
        ..Errors::default()
    };
    let read = health(m.clone());
    let state = |h: &FeatureHealth, measure: &str| {
        let c = h.targets.iter().find(|c| c.measure == measure).unwrap();
        (c.state, c.why.clone())
    };
    assert_eq!(state(&read, "error_free_sessions").0, targets::MET);
    assert!(read.target_drafts.error_free_sessions.is_some());

    m.unread = vec![Unread::Pages];
    (m.pages, m.speed) = (Vec::new(), None);
    let h = health(m);
    for measure in ["error_free_sessions", "lcp_p75_ms"] {
        assert_eq!(state(&h, measure), (targets::UNCHECKED, None), "{measure}");
    }
    assert!(h.target_drafts.error_free_sessions.is_none());
    assert!(h.unchecked.contains(&Unread::Pages.sentence().to_owned()));
    assert!(!h.unchecked.iter().any(|u| u.contains("no page speed")));
    for label in ["Sessions with errors", "Speed"] {
        let s = h.signals.iter().find(|s| s.label == label).unwrap();
        assert_eq!((s.value.as_str(), s.tone), ("—", "muted"));
    }
}

/// `/orders/1` and `/orders/2` are one page: all its visits count in its
/// speed and its errors, not those of the 8 orders seen the most.
#[tokio::test]
async fn addresses_that_differ_by_an_id_are_one_page() {
    let order = |i: usize| Some(format!("/orders/{i}"));
    let mut all = on("orders", "/orders", "production", 20);
    for (event, props) in [
        ("$vital", r#"{"$name":"LCP","$value":3000}"#),
        ("$error", r#"{"$message":"boom"}"#),
    ] {
        for mut e in on("orders", event, "production", 20) {
            e.event = event.into();
            e.feature = None;
            e.properties = props.into();
            all.push(e);
        }
    }
    for (i, e) in all.iter_mut().enumerate() {
        e.path = order(i % 20);
    }
    let (_dir, q) = crate::whole::tests::engine(&all, 100);
    let f = crate::Filters::default();
    let pages = read::pages(&q, "p", "events", &f, "orders", false)
        .await
        .unwrap();
    assert_eq!(pages, [("/orders/:id".to_owned(), 20)]);
    let (speed, total) = read::speed(&q, "p", "events", &f, &pages).await.unwrap();
    assert_eq!((speed.len(), speed[0].samples), (1, 20));
    assert_eq!(total.map(|t| t.1), Some(20));
    let paths = [pages[0].0.clone()];
    let map = openlens_featuremap::parse(
        "features:\n  - key: orders\n    name: Orders\n    entry: { routes: ['/orders/*'] }\n",
    )
    .map
    .unwrap();
    let days = crate::mapdays::MapDays::load(&q, "p", None).await.unwrap();
    let errors = read::errors(&q, "p", &map, &days, &f, "orders", &paths)
        .await
        .unwrap();
    assert_eq!((errors.sessions, errors.with_errors), (20, 20));
}

/// Performance on the pages is that of Home, on the same visits: a visit
/// counts once, and one slow page is enough for it not to be good. A page
/// without a measured visit has no share.
#[tokio::test]
async fn performance_on_the_pages_is_that_of_home() {
    let vital = |visit: &str, path: &str, name: &str, value: i64| {
        let mut e = crate::whole::tests::event(visit, visit, "$vital");
        e.uuid = format!("{visit}-{path}-{name}");
        e.path = Some(path.into());
        e.properties = format!(r#"{{"$name":"{name}","$value":{value}}}"#);
        e
    };
    let seen = |visit: &str, path: &str| {
        let mut e = crate::whole::tests::event(visit, visit, "$pageview");
        e.path = Some(path.into());
        e
    };
    let all = [
        vital("both", "/a", "LCP", 1_000),
        vital("both", "/b", "LCP", 5_000),
        vital("click", "/a", "INP", 100),
        // Painted once its tab was shown: not a measure.
        vital("behind", "/b", "LCP", 120_000),
        seen("silent", "/a"),
        seen("silent-too", "/c"),
    ];
    let (_dir, q) = crate::whole::tests::engine(&all, 100);
    let f = crate::Filters::default();
    let pages = ["/a", "/b", "/c"].map(|p| (p.to_owned(), 1));
    let read = read::performance(&q, "p", "events", &f, &pages);
    let (by, whole) = read.await.unwrap();
    assert_eq!(by.get("/a"), Some(&Visits::of(2, 2)));
    assert_eq!(by.get("/b"), Some(&Visits::of(0, 1)));
    assert_eq!(by.get("/c"), None);
    assert_eq!(Visits::default().share, None, "never 0%");
    assert_eq!(whole, Visits::of(1, 2));
    let home = crate::board(&q, "p", &f, None).await.unwrap().home;
    assert_eq!(home.performance.unwrap().now, whole);
}

/// The slowest page comes first, and those without a measure last. The part
/// that weighs most is given in ms, of the whole load.
#[tokio::test]
async fn the_slowest_page_comes_first_with_its_heaviest_part_in_ms() {
    let mut m = fine();
    let page = |path: &str, p75| PageHealth {
        path: path.into(),
        p75,
        ..PageHealth::default()
    };
    m.pages = vec![
        page("/none", None),
        page("/fast", Some(900.0)),
        page("/slow", Some(2_900.0)),
        page("/none-too", None),
    ];
    let h = describe("export", "Export", "production", m);
    let order: Vec<_> = h.pages.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(order, ["/slow", "/fast", "/none", "/none-too"]);

    let mut e = crate::whole::tests::event("u", "s", "$vital");
    e.path = Some("/slow".into());
    e.properties = r#"{"$name":"LCP","$value":2900,"$ttfb":1300,"$load_delay":700,"$load_time":500,"$render_delay":400}"#.into();
    let (_dir, q) = crate::whole::tests::engine(&[e], 100);
    let f = crate::Filters::default();
    let pages = [("/slow".to_owned(), 1)];
    let (speed, _) = read::speed(&q, "p", "events", &f, &pages).await.unwrap();
    let cause = speed[0].cause.as_ref().unwrap();
    let ms = |v: Option<f64>| v.map(f64::round);
    assert_eq!((cause.cause, cause.samples), ("first_byte", 1));
    assert_eq!(
        (ms(cause.part_ms), ms(cause.load_ms)),
        (Some(1300.0), Some(2900.0))
    );
}

/// Too many slow first bytes to read them all: the latest are read, the
/// same ones each time.
#[tokio::test]
async fn the_latest_slow_first_bytes_are_kept() {
    use openlens_storage::{FlushPolicy, Writer};
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    // The server was slow two days ago, and the connection since.
    for (days, connect, server) in [(2, 10, 2000), (1, 2000, 10)] {
        let mut slow = on("export", "/export", "production", 3000);
        for e in &mut slow {
            e.uuid = format!("{days}-{}", e.uuid);
            e.event = "$vital".into();
            e.timestamp -= chrono::Duration::days(days);
            e.properties = format!(
                r#"{{"$name":"TTFB","$value":2030,"$rating":"poor","$wait":10,"$dns":10,"$connect":{connect},"$server":{server}}}"#
            );
        }
        w.append(&slow).unwrap();
        w.flush().unwrap();
    }
    let q = openlens_query::QueryEngine::new(dir.path(), openlens_query::Limits::default());
    let f = crate::Filters::default();
    let w = f.clause(DAYS).unwrap();
    let q = q.with_params(&f.params().unwrap());
    let by = read::first_bytes(&q, "p", "events", &w, &["/export".to_owned()])
        .await
        .unwrap();
    let b = &by["/export"];
    let parts: Vec<(&str, i64)> = b.parts.iter().map(|p| (p.part, p.samples)).collect();
    assert_eq!(parts, [("connection", 3000), ("server", 2000)]);
}
