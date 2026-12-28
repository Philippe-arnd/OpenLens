use super::record::{Follow, fallback, follow, number_of, on_repo, record, valid_url};
use super::*;
use crate::FlagCohort;

fn t(baseline: f64, n: i64, up: bool) -> Ticket {
    Ticket {
        fp: "f".into(),
        kind: "error".into(),
        subject: "s".into(),
        title: "t".into(),
        metric: Some("error_rate".into()),
        baseline: Some(baseline),
        baseline_n: n,
        target: None,
        up,
        created: "2026-11-01".into(),
        issue: None,
        closed: None,
        shipped_in: None,
        outcome: None,
        flag: None,
        method: None,
        recorded: false,
    }
}

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// Shipped on Monday 2026-11-02: `before` are the weeks just before
/// it (oldest first), `after` the weeks from it.
fn series(before: &[f64], after: &[f64]) -> Vec<(String, f64)> {
    let ship = d("2026-11-02");
    let n = before.len() as i64;
    before
        .iter()
        .enumerate()
        .map(|(i, v)| (ship - chrono::Duration::weeks(n - i as i64), *v))
        .chain(
            after
                .iter()
                .enumerate()
                .map(|(i, v)| (ship + chrono::Duration::weeks(i as i64), *v)),
        )
        .map(|(m, v)| (m.format("%Y-%m-%d").to_string(), v))
        .collect()
}

fn on(weekly: &[(String, f64)], after: f64, n: i64, share: bool) -> Measures<'_> {
    Measures {
        after,
        after_n: n,
        share,
        weekly,
        shipped: Some(d("2026-11-02")),
        today: d("2026-11-16"),
        cohort: None,
    }
}

fn cohort(with: f64, with_n: i64, without: f64, without_n: i64) -> Cohort {
    Cohort {
        flag: "new-checkout".into(),
        with,
        with_n,
        without,
        without_n,
        p: crate::stats::two_proportions(with, with_n, without, without_n),
    }
}

const NORMAL: [f64; 8] = [100.0, 110.0, 90.0, 105.0, 95.0, 100.0, 108.0, 92.0];

#[test]
fn a_change_within_normal_weekly_variation_is_inconclusive() {
    let w = series(&NORMAL, &[104.0, 106.0]);
    let v = verdict(&t(100.0, 500, true), &on(&w, 105.0, 500, false));
    assert_eq!(
        (v.word.as_str(), v.method.as_str()),
        (INCONCLUSIVE, "control_chart")
    );
    assert!(
        v.evidence.contains("3σ") && v.evidence.contains("8 weeks before"),
        "{}",
        v.evidence
    );
}

#[test]
fn a_step_outside_the_band_is_judged_in_the_metrics_direction() {
    let up = series(&NORMAL, &[160.0, 165.0]);
    let down = series(&NORMAL, &[40.0, 45.0]);
    let judge = |w: &[(String, f64)], better_up: bool| {
        verdict(&t(100.0, 500, better_up), &on(w, 0.0, 500, false)).word
    };
    assert_eq!(judge(&up, true), IMPROVED);
    assert_eq!(judge(&up, false), WORSE);
    assert_eq!(judge(&down, true), WORSE);
    assert_eq!(judge(&down, false), IMPROVED);
    // Flat weeks before: a 5% band around their mean.
    let flat = [100.0; 6];
    assert_eq!(judge(&series(&flat, &[103.0, 104.0]), true), INCONCLUSIVE);
    assert_eq!(judge(&series(&flat, &[110.0, 112.0]), true), IMPROVED);
}

#[test]
fn the_chart_needs_four_weeks_before_and_waits_for_two_after() {
    // Three weeks of history: not a chart.
    let short = series(&[100.0, 110.0, 90.0], &[160.0, 165.0]);
    let v = verdict(&t(100.0, 500, true), &on(&short, 160.0, 500, false));
    assert_ne!(v.method, "control_chart");
    // Shipped on a Wednesday, checked 14 days later: one full week
    // after, so the check waits; a few days on, it can run.
    let w = series(&NORMAL, &[]);
    assert!(waiting(&w, d("2026-11-04"), d("2026-11-18")));
    assert!(!waiting(&w, d("2026-11-04"), d("2026-11-23")));
    assert!(
        !waiting(&[], d("2026-11-04"), d("2026-11-18")),
        "no series: no wait"
    );
}

#[test]
fn a_flagged_ticket_is_judged_on_its_cohorts() {
    let mut tk = t(0.2, 500, false);
    tk.flag = Some("new-checkout".into());
    // The weekly series shows nothing, the cohorts a clear drop in errors.
    let w = series(&NORMAL, &[100.0, 101.0]);
    let mut m = on(&w, 0.2, 500, true);
    m.cohort = Some(cohort(0.05, 2000, 0.10, 2000));
    let v = verdict(&tk, &m);
    assert_eq!((v.word.as_str(), v.method.as_str()), (IMPROVED, "flag"));
    assert!(v.evidence.contains("2000 sessions") && v.evidence.contains("p = "));
    // More errors with the flag: worse.
    m.cohort = Some(cohort(0.10, 2000, 0.05, 2000));
    assert_eq!(verdict(&tk, &m).word, WORSE);
    // The same gap on a handful of sessions: no test, inconclusive.
    m.cohort = Some(cohort(0.05, 10, 0.10, 2000));
    assert_eq!(verdict(&tk, &m).word, INCONCLUSIVE);
    // Not seen on any session: judged without the flag.
    m.cohort = Some(cohort(0.0, 0, 0.10, 2000));
    assert_ne!(verdict(&tk, &m).method, "flag");
}

/// A retirement flag (#1082): the verdict says what its cohorts leave
/// out and what they do not measure.
#[test]
fn a_retirement_flag_says_what_its_verdict_leaves_out() {
    let mut tk = t(0.6, 500, true);
    tk.metric = Some("task_completion".into());
    tk.flag = Some("retire-export".into());
    let w = series(&NORMAL, &[100.0, 101.0]);
    let mut m = on(&w, 0.6, 500, true);
    let mut c = cohort(0.61, 2000, 0.60, 2000);
    c.flag = "retire-export".into();
    m.cohort = Some(c);
    let v = verdict(&tk, &m);
    assert_eq!((v.word.as_str(), v.method.as_str()), (INCONCLUSIVE, "flag"));
    assert!(
        v.evidence.contains("`export` is hidden with the flag")
            && v.evidence
                .contains("Retention and feedback are not measured")
            && v.evidence.contains("does not prove"),
        "{}",
        v.evidence
    );
    // Any other flag: no such note.
    m.cohort = Some(cohort(0.61, 2000, 0.60, 2000));
    assert!(!verdict(&tk, &m).evidence.contains("not measured"));
}

#[test]
fn cohorts_measure_errors_and_tasks_only() {
    let c = FlagCohort {
        flag: "f".into(),
        with: crate::CohortStats {
            sessions: 40,
            error_rate: 0.1,
            ..Default::default()
        },
        without: crate::CohortStats::default(),
        p_errors: Some(0.5),
        p_tasks: None,
        p_value: None,
    };
    assert!(cohort_for(&c, "error_rate").is_some_and(|x| x.with_n == 40 && x.p == c.p_errors));
    assert!(cohort_for(&c, "avg_secs").is_none());
}

/// A ticket on the value (D-165), or on tasks per session from before
/// it, is judged on the cohorts' task completion.
#[test]
fn a_ticket_on_tasks_per_session_reads_the_cohorts_task_completion() {
    let side = |completed: i64| crate::CohortStats {
        sessions: 400,
        tasks_per_session: 2.0,
        value: crate::TaskValue::new(300, completed, true),
        ..Default::default()
    };
    let c = FlagCohort {
        flag: "f".into(),
        with: side(240),
        without: side(150),
        p_errors: None,
        p_tasks: Some(0.9),
        p_value: Some(0.001),
    };
    for metric in ["task_completion", "tasks_per_session"] {
        let x = cohort_for(&c, metric);
        assert!(
            x.as_ref()
                .is_some_and(|x| x.with > x.without && x.with_n == 300 && x.p == c.p_value),
            "{metric}: {x:?}"
        );
    }
}

#[test]
fn without_history_shares_keep_the_test_and_other_metrics_are_inconclusive() {
    // Errors 20% → 10% on 500 sessions each: improved, significant.
    let v = verdict(&t(0.2, 500, false), &on(&[], 0.1, 500, true));
    assert_eq!(
        (v.word.as_str(), v.method.as_str()),
        (IMPROVED, "before_after")
    );
    assert!(v.evidence.contains("500 sessions") && v.evidence.contains("p = "));
    // 20% → 19%: within chance.
    assert_eq!(
        verdict(&t(0.2, 500, false), &on(&[], 0.19, 500, true)).word,
        INCONCLUSIVE
    );
    // Errors up: worse.
    assert_eq!(
        verdict(&t(0.1, 500, false), &on(&[], 0.2, 500, true)).word,
        WORSE
    );
    // Too few sessions for a test: no 5% rule any more.
    assert_eq!(
        verdict(&t(0.2, 10, false), &on(&[], 0.1, 10, true)).word,
        INCONCLUSIVE
    );
    // Not a share, no weekly series: inconclusive, even on a large move.
    let v = verdict(&t(100.0, 0, true), &on(&[], 150.0, 0, false));
    assert_eq!((v.word.as_str(), v.method.as_str()), (INCONCLUSIVE, "none"));
}

/// A ticket on the share of *Not great* counts answers (#1124, D-187):
/// under 3 on a side it is not judged; the test needs 30 on each side.
#[test]
fn a_not_great_ticket_counts_answers_with_the_mood_floors() {
    let mut tk = t(0.4, 40, false);
    tk.metric = Some("not_great:export".into());
    let v = verdict(&tk, &on(&[], 0.1, 40, true));
    assert_eq!(
        (v.word.as_str(), v.method.as_str()),
        (IMPROVED, "before_after")
    );
    assert!(v.evidence.contains("40 answers") && !v.evidence.contains("sessions"));
    tk.baseline_n = 2;
    let v = verdict(&tk, &on(&[], 0.1, 40, true));
    assert_eq!(v.word, INCONCLUSIVE);
    assert!(
        v.evidence.contains("under 3 answers on a side, not judged"),
        "{}",
        v.evidence
    );
    tk.baseline_n = 12;
    let v = verdict(&tk, &on(&[], 0.0, 12, true));
    assert_eq!(v.word, INCONCLUSIVE);
    assert!(
        v.evidence.contains("under 30 answers on a side, no test"),
        "{}",
        v.evidence
    );
}

#[test]
fn the_learning_log_counts_the_new_words_and_reads_the_old_one() {
    let with = |w: &str| Ticket {
        outcome: Some((w.into(), String::new())),
        ..t(0.1, 1, false)
    };
    let mut all = vec![
        with(IMPROVED),
        with(WORSE),
        with("no effect"),
        with("no metric"),
        t(0.1, 1, false),
    ];
    read_old(&mut all);
    let l = Learning::of(&all);
    assert_eq!(l.inconclusive, 1, "no effect reads as inconclusive");
    assert_eq!(l.measured, l.improved + l.worse + l.inconclusive);
    assert!(
        l.measured < all.len(),
        "no metric and waiting are not measured"
    );
}

fn gh(api: &str) -> GitHub {
    GitHub {
        api: api.into(),
        repo: "acme/shop".into(),
        token: "t".into(),
    }
}

/// D-166: only an issue on the project's own repository, on GitHub's web
/// host for the configured API and with the same number, is read and
/// commented by the hourly pass; any other address is never written to.
#[test]
fn only_an_issue_on_the_projects_repository_is_read_and_commented() {
    let com = gh("https://api.github.com");
    let url = "https://github.com/Acme/Shop/issues/12";
    assert_eq!(number_of(url), 12);
    assert!(on_repo(url, &com, 12));
    assert!(on_repo(
        "https://github.com/acme/shop/issues/12/#top",
        &com,
        12
    ));
    let ghe = gh("https://ghe.example/api/v3");
    assert!(on_repo("https://ghe.example/acme/shop/issues/12", &ghe, 12));
    for (u, n) in [
        ("https://github.com/acme/shop/issues/12", 13),
        ("https://github.com/other/shop/issues/12", 12),
        ("https://github.com/acme/shopping/issues/12", 12),
        ("https://evil.example/acme/shop/issues/12", 12),
        ("https://github.com.evil.example/acme/shop/issues/12", 12),
        ("https://user@github.com/acme/shop/issues/12", 12),
        ("https://github.com/x/acme/shop/issues/12", 12),
        ("https://gitlab.example/acme/shop/-/issues/12", 0),
    ] {
        assert!(!on_repo(u, &com, n), "{u} #{n}");
    }
    assert!(!on_repo("https://github.com/acme/shop/issues/12", &ghe, 12));
    assert_eq!(number_of("https://tracker.example/browse/APP-12"), 0);
    assert!(!valid_url("javascript:alert(1)"));
    assert!(!valid_url("https://a.example/x y"));
}

fn issue(url: &str, recorded: bool) -> Ticket {
    Ticket {
        issue: Some((number_of(url), url.into())),
        recorded,
        ..t(0.1, 1, false)
    }
}

/// A ticket OpenLens filed before D-166 is followed by its number on the
/// configured repository, as before (renamed repository included), and
/// waits without one; an agent's GitHub issue that cannot be commented
/// waits for its comment; another tracker is followed from the agent.
#[test]
fn old_tickets_keep_their_repository_and_github_issues_wait_for_their_comment() {
    let com = gh("https://api.github.com");
    let old = issue("https://github.com/acme/old-name/issues/7", false);
    assert!(matches!(follow(&old, Some(&com)), Follow::GitHub(_)));
    assert!(matches!(follow(&old, None), Follow::Wait));
    let ours = issue("https://github.com/acme/shop/issues/7", true);
    assert!(matches!(follow(&ours, Some(&com)), Follow::GitHub(_)));
    assert!(matches!(follow(&ours, None), Follow::Wait));
    let elsewhere = issue("https://github.com/other/repo/issues/7", true);
    assert!(matches!(follow(&elsewhere, Some(&com)), Follow::Wait));
    let tracker = issue("https://tracker.example/browse/APP-7", true);
    assert!(matches!(follow(&tracker, Some(&com)), Follow::Agent));
    assert!(matches!(follow(&tracker, None), Follow::Agent));
}

fn store() -> (Meta, String) {
    let meta = Meta::in_memory().unwrap();
    let p = meta.create_project("shop", None).unwrap();
    (meta, p.id)
}

fn draft_on(day: &str) -> Draft {
    Draft {
        ticket: Ticket {
            created: day.into(),
            ..t(0.1, 1, false)
        },
        markdown: String::new(),
        app_outcomes: Vec::new(),
    }
}

/// `closed` lies between the ticket's day and today; a new address or a
/// new closing day forgets the release found for the old one.
#[test]
fn recording_checks_the_closing_day_and_forgets_the_old_issues_release() {
    let (meta, p) = store();
    let today = d("2026-12-20");
    let a = (1, "https://tracker.example/1".to_owned());
    for bad in ["2026-11-30", "2026-12-21"] {
        let r = record(
            &meta,
            &p,
            draft_on("2026-12-01"),
            a.clone(),
            Some(bad.into()),
            today,
        );
        assert!(r.is_err(), "{bad}");
    }
    let t = record(
        &meta,
        &p,
        draft_on("2026-12-01"),
        a.clone(),
        Some("2026-12-05".into()),
        today,
    )
    .unwrap();
    assert!(t.recorded && t.closed.is_some());
    let mut all = load(&meta, &p);
    all[0].shipped_in = Some("v2|2026-12-06".into());
    save(&meta, &p, &all);
    // A new closing day: the release found for the old one is forgotten.
    let t = record(
        &meta,
        &p,
        draft_on("2026-12-01"),
        a.clone(),
        Some("2026-12-07".into()),
        today,
    )
    .unwrap();
    assert!(t.shipped_in.is_none() && t.closed.as_deref() == Some("2026-12-07"));
    let mut all = load(&meta, &p);
    all[0].shipped_in = Some("v2|2026-12-08".into());
    save(&meta, &p, &all);
    // Another issue: its closing day and release are its own.
    let b = (2, "https://tracker.example/2".to_owned());
    let t = record(&meta, &p, draft_on("2026-12-01"), b, None, today).unwrap();
    assert!(t.shipped_in.is_none() && t.closed.is_none());
    assert_eq!(load(&meta, &p).len(), 1, "one ticket for the finding");
}

/// Measured tickets do not count toward the limit: only those still
/// followed do.
#[test]
fn measured_tickets_leave_room_for_new_ones() {
    let (meta, p) = store();
    let measured: Vec<Ticket> = (0..MAX_TICKETS)
        .map(|i| Ticket {
            fp: format!("m{i}"),
            outcome: Some((IMPROVED.into(), String::new())),
            ..t(0.1, 1, false)
        })
        .collect();
    save(&meta, &p, &measured);
    let today = d("2026-12-20");
    let a = (1, "https://tracker.example/1".to_owned());
    assert!(record(&meta, &p, draft_on("2026-12-20"), a.clone(), None, today).is_ok());
    let open: Vec<Ticket> = (0..MAX_TICKETS)
        .map(|i| Ticket {
            fp: format!("o{i}"),
            ..t(0.1, 1, false)
        })
        .collect();
    save(&meta, &p, &open);
    assert!(record(&meta, &p, draft_on("2026-12-20"), a, None, today).is_err());
}

/// A finding that left the findings is recorded from its ticket still
/// followed, else from its proposal's draft (D-114's fallback).
#[test]
fn a_finding_gone_falls_back_to_its_ticket_or_its_proposal() {
    let followed = Ticket {
        fp: "f1".into(),
        title: "followed".into(),
        ..t(0.1, 1, false)
    };
    let measured = Ticket {
        fp: "f2".into(),
        outcome: Some((IMPROVED.into(), String::new())),
        ..t(0.1, 1, false)
    };
    let proposal = crate::commands::actions::Tracked {
        id: "f2".into(),
        finding: crate::commands::actions::Finding {
            kind: "error".into(),
            subject: "s".into(),
            title: "t".into(),
            evidence: Vec::new(),
            links: Vec::new(),
            impact: 0.0,
            confidence: 0.0,
            app_outcomes: Vec::new(),
        },
        since: "2026-12-01".into(),
        proposed: Some(crate::commands::actions::Proposal {
            day: "2026-12-01".into(),
            note: String::new(),
            draft: Draft {
                ticket: Ticket {
                    title: "proposed".into(),
                    ..t(0.1, 1, false)
                },
                markdown: "md".into(),
                app_outcomes: Vec::new(),
            },
            case: Default::default(),
        }),
        approved: None,
        dismissed: None,
        asked: None,
    };
    let tickets = [followed, measured];
    let props = [proposal];
    assert_eq!(
        fallback("f1", &tickets, &props).unwrap().ticket.title,
        "followed"
    );
    assert_eq!(
        fallback("f2", &tickets, &props).unwrap().ticket.title,
        "proposed"
    );
    assert!(fallback("f3", &tickets, &props).is_none());
}
