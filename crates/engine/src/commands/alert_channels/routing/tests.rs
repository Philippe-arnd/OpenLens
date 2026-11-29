use super::*;

fn msg(rule: &str) -> Message {
    Message {
        project: "journal".into(),
        title: "t".into(),
        body: "b".into(),
        rule: rule.into(),
        resolved: false,
        pass: Pass::Now,
    }
}

#[test]
fn the_default_routing_takes_every_message_it_took_before() {
    let r = Routing::default();
    for rule in [
        "down",
        "env:staging:down",
        "cert",
        "traffic",
        "failing",
        "route:GET /a",
        "insight:slow_pages:/a",
        "error:abc",
        "budget_burn",
        "job:nightly:missed",
        "announcement",
        "something_new",
    ] {
        assert!(r.accepts(&msg(rule)), "{rule}");
        let resolved = Message {
            resolved: true,
            ..msg(rule)
        };
        assert!(r.accepts(&resolved), "{rule} resolved");
        let held = Message {
            pass: Pass::Held,
            ..msg(rule)
        };
        assert!(r.accepts(&held), "{rule} after quiet hours");
        let quiet = Message {
            pass: Pass::Quiet,
            ..msg(rule)
        };
        assert!(!r.accepts(&quiet), "{rule}: quiet hours hold it, as before");
    }
    assert_eq!(
        serde_json::from_str::<Routing>("{}").ok(),
        Some(Routing::default()),
        "a stored channel without routing reads as the default"
    );
}

#[test]
fn each_dimension_filters_on_its_own() {
    let only_down = Routing {
        rules: vec!["down".into()],
        ..Routing::default()
    };
    assert!(only_down.accepts(&msg("down")));
    assert!(
        only_down.accepts(&msg("env:staging:down")),
        "an environment's down is a down"
    );
    assert!(!only_down.accepts(&msg("traffic")));
    assert!(
        !only_down.accepts(&msg("something_new")),
        "an unknown rule is in no group"
    );

    let production = Routing {
        environments: vec!["production".into()],
        ..Routing::default()
    };
    assert!(production.accepts(&msg("down")));
    assert!(!production.accepts(&msg("env:staging:down")));

    let some_projects = Routing {
        projects: vec!["kanban".into()],
        ..Routing::default()
    };
    assert!(!some_projects.accepts(&msg("down")));
    let kanban = Message {
        project: "kanban".into(),
        ..msg("down")
    };
    assert!(some_projects.accepts(&kanban));

    let critical = Routing {
        min_severity: Severity::Critical,
        ..Routing::default()
    };
    assert!(critical.accepts(&msg("down")));
    assert!(critical.accepts(&msg("env:staging:cert_expired")));
    assert!(!critical.accepts(&msg("traffic")));
    let warning = Routing {
        min_severity: Severity::Warning,
        ..Routing::default()
    };
    assert!(warning.accepts(&msg("traffic")));
    assert!(!warning.accepts(&msg("insight:slow_pages:/a")));

    let no_resolutions = Routing {
        resolutions: false,
        ..Routing::default()
    };
    assert!(no_resolutions.accepts(&msg("down")));
    let back = Message {
        resolved: true,
        ..msg("down")
    };
    assert!(!no_resolutions.accepts(&back));
}

#[test]
fn a_channel_that_ignores_quiet_hours_gets_a_held_message_once() {
    let ignores = Routing {
        quiet_hours: false,
        ..Routing::default()
    };
    let respects = Routing::default();
    let at = |pass| Message {
        pass,
        ..msg("traffic")
    };
    // Raised during quiet hours: the channel that ignores them gets it
    // now, the other when they end; neither gets it twice.
    assert!(ignores.accepts(&at(Pass::Quiet)));
    assert!(!ignores.accepts(&at(Pass::Held)));
    assert!(!respects.accepts(&at(Pass::Quiet)));
    assert!(respects.accepts(&at(Pass::Held)));
    // Outside quiet hours (and *down*, never held), both get it now.
    assert!(ignores.accepts(&at(Pass::Now)));
    assert!(respects.accepts(&at(Pass::Now)));
}

#[test]
fn a_test_passes_every_filter_but_the_project() {
    let narrow = Routing {
        rules: vec!["down".into()],
        environments: vec!["staging".into()],
        min_severity: Severity::Critical,
        resolutions: false,
        ..Routing::default()
    };
    assert!(narrow.accepts(&msg("test")));
    let elsewhere = Routing {
        projects: vec!["kanban".into()],
        ..Routing::default()
    };
    assert!(!elsewhere.accepts(&msg("test")));
}

#[test]
fn a_routing_is_checked_and_normalized() {
    let r = Routing {
        rules: vec![" down".into(), "down".into(), String::new()],
        ..Routing::default()
    }
    .normalized();
    assert_eq!(r.rules, vec!["down".to_owned()]);
    let bad_rule = Routing {
        rules: vec!["everything".into()],
        ..Routing::default()
    };
    assert!(bad_rule.validate(true).is_err());
    let projects = Routing {
        projects: vec!["journal".into()],
        ..Routing::default()
    };
    assert!(projects.validate(true).is_ok());
    assert!(
        projects.validate(false).is_err(),
        "a project's channel takes no project list"
    );
    let bad_env = Routing {
        environments: vec!["a b".into()],
        ..Routing::default()
    };
    assert!(bad_env.validate(true).is_err());
}

#[test]
fn a_run_of_failures_counts_messages_not_attempts() {
    let d = |attempt, ok: bool| AlertDelivery {
        at: 0,
        project: "journal".into(),
        rule: "down".into(),
        attempt,
        status: Some(if ok { 200 } else { 503 }),
        error: (!ok).then(|| "HTTP 503".into()),
        excerpt: None,
    };
    // Newest first: two messages, each failed three times, then a
    // delivered one.
    let log = vec![
        d(3, false),
        d(2, false),
        d(1, false),
        d(3, false),
        d(2, false),
        d(1, false),
        d(1, true),
        d(1, false),
    ];
    assert_eq!(failed_in_a_row(&log), 2);
    let retried_ok = vec![d(2, true), d(1, false), d(1, false)];
    assert_eq!(failed_in_a_row(&retried_ok), 0);
    let five: Vec<_> = (0..FLAG_AFTER).map(|_| d(1, false)).collect();
    assert!(failed_in_a_row(&five) >= FLAG_AFTER);
}
