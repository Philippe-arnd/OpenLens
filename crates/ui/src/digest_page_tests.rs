//! The digest's page: its cards, what each part says when it was not read,
//! and what a share link never shows.

use super::*;
use openlens_engine::digest_week::{
    AccountsWeek, DecisionsWeek, FeedbackWeek, FrictionLine, ReleasesWeek, VitalChange,
};
use openlens_engine::rules::features::BelowTarget;
use openlens_engine::{Delta, MapChange, OpenAlert, PeopleDelta, Rollout};

const P: ProjectInfo<'static> = ProjectInfo {
    id: "p1",
    name: "Shop",
    key: "k",
};

fn share(kpi: &str, name: &str, now: f64, before: f64, clear: bool) -> Measure {
    Measure {
        kpi: kpi.into(),
        name: name.into(),
        share: true,
        now: Some(now),
        before: Some(before),
        change: Some(now - before),
        clear: Some(clear),
        ..Measure::default()
    }
}

/// A week with something in every part.
fn week() -> Digest {
    Digest {
        story: vec!["229 active people, 15% fewer than the week before.".into()],
        measures: vec![
            Measure {
                kpi: "active_people".into(),
                name: "Active people".into(),
                now: Some(229.0),
                before: Some(268.0),
                change: Some(-0.145),
                ..Measure::default()
            },
            share("error_rate", "Sessions with errors", 0.025, 0.024, false),
            share(
                "success:reports",
                "Success rate of reports",
                0.55,
                0.70,
                true,
            ),
        ],
        rollouts: Some(vec![Rollout {
            flag: "secret-flag".into(),
            enabled: Some(true),
            rollout: Some(20),
            deleted: false,
        }]),
        alerts_open: Some(vec![OpenAlert {
            rule: "r1".into(),
            since: "2026-12-18".into(),
            cause: "Checkout fails".into(),
        }]),
        decisions: Some(DecisionsWeek {
            waiting: 5,
            titles: vec![
                "Sort reports?".into(),
                "Repair pay?".into(),
                "Third?".into(),
            ],
        }),
        users: PeopleDelta {
            now: 229,
            before: 268,
            ..PeopleDelta::default()
        },
        sessions: Delta {
            now: 40,
            before: 50,
        },
        tasks: vec![("reports".into(), Delta { now: 9, before: 4 })],
        releases: vec![("v2.5".into(), "Not analysed yet".into())],
        release_week: Some(ReleasesWeek {
            shipped: 3,
            ..ReleasesWeek::default()
        }),
        findings: vec![crate::analysed::finding(
            openlens_engine::findings::Kind::Feature,
            "export",
            "painful",
        )],
        map_change: Some(MapChange {
            from: Some(1),
            to: 2,
            on: "2026-12-22".into(),
        }),
        map_status: [(
            "reports".to_owned(),
            MapStatus::Changed {
                on: "2026-12-22".into(),
            },
        )]
        .into(),
        frictions: vec![FrictionLine {
            what: "Dead clicks".into(),
            page: Some("/checkout".into()),
            element: Some("Pay".into()),
            sessions: 9,
            share: 0.2,
            before: 2,
        }],
        below_target: vec![BelowTarget {
            feature: "checkout".into(),
            name: "Checkout".into(),
            measure: "completion",
            label: "Finished",
            target: 0.8,
            value: 0.6,
            sample: 25,
            unit: "sessions",
            page: None,
        }],
        vitals: vec![VitalChange {
            name: "LCP".into(),
            before: Some(2000.0),
            now: 2400.0,
            rating: "good".into(),
            samples: 90,
            samples_before: 80,
        }],
        accounts: Some(AccountsWeek {
            listed: 3,
            active: 2,
            falls: vec![("Acme".into(), -40)],
        }),
        feedback: Some(FeedbackWeek {
            total: 4,
            mean: Some(3.5),
            low: 1,
            top: Some(("export".into(), 3)),
        }),
        mood: Some(openlens_engine::mood_score::MoodScore {
            shown: 7,
            ..Default::default()
        }),
        goals: vec![("Sessions with errors under 3%".into(), "on track".into())],
        ..Digest::default()
    }
}

fn page(d: &Digest, quotes: Option<&[Quote]>) -> String {
    let view = DigestView {
        digest: d,
        quotes,
        email: DigestEmail::Nothing,
    };
    digest(&P, &view).into_string()
}

/// The part of `html` from `from` to the next `to`.
fn part<'a>(html: &'a str, from: &str, to: &str) -> &'a str {
    let s = &html[html.find(from).unwrap_or_else(|| panic!("{from}: {html}"))..];
    &s[..s.find(to).unwrap()]
}

#[test]
fn a_week_is_four_cards_and_the_rest_is_closed() {
    let quote = Quote {
        text: "I cannot <b>sort</b>".into(),
        feature: Some("Reports".into()),
    };
    let html = page(&week(), Some(&[quote]));
    assert!(!html.contains(" style="));
    assert!(html.contains("<strong>229 active people</strong>, 15% fewer"));
    // The shell takes the title out, to put the tabs under it.
    let main = part(&html, crate::PAGE_START, "</main>");
    assert!(
        main.starts_with("<!--page--><div class=\"heading\">"),
        "{main}"
    );

    let numbers = part(&html, "id=\"dg-numbers\"", "</section>");
    // People: an arrow and no colour. A share: a colour once it is clear,
    // and never alone.
    assert!(
        numbers.contains("#i-down") && numbers.contains("−39"),
        "{numbers}"
    );
    assert!(numbers.contains("No clear change"), "{numbers}");
    assert!(numbers.contains("tone-worse") && numbers.contains("−15.0 points"));
    assert_eq!(numbers.matches("tone-").count(), 1, "{numbers}");
    assert!(numbers.contains("map changed on 2026-12-22"), "{numbers}");
    assert!(numbers.contains("v1 → v2"), "{numbers}");

    let decide = part(&html, "id=\"dg-decide\"", "</section>");
    assert!(decide.contains("Repair pay?") && !decide.contains("Third?"));
    assert!(decide.contains("See the 5") && decide.contains("Not analysed yet"));

    let changed = part(&html, "id=\"dg-changed\"", "</section>");
    for has in [
        "v2.5",
        "And 2 more releases.",
        "secret-flag",
        "on for 20% now",
        "Still open: Checkout fails",
    ] {
        assert!(changed.contains(has), "{has}: {changed}");
    }
    let said = part(&html, "id=\"dg-said\"", "</section>");
    assert!(
        said.contains("I cannot &lt;b&gt;sort") && said.contains("Reports"),
        "{said}"
    );

    let more = part(
        &html,
        "<details class=\"card disclose dg-more\">",
        "</main>",
    );
    for has in [
        "All visitors",
        "Sessions",
        "Completed: reports",
        "Feature export: painful",
        "Below target",
        "Dead clicks",
        "Web Vitals",
        "Acme",
        "The mood check was shown 7 times",
        "Sessions with errors under 3%",
    ] {
        assert!(more.contains(has), "{has}: {more}");
    }
}

/// The same number twice is said in words, and a measure without a number
/// has only its reason.
#[test]
fn a_number_that_did_not_move_is_no_change() {
    let mut d = week();
    d.measures = vec![
        Measure {
            kpi: "active_people".into(),
            name: "Active people".into(),
            now: Some(178.0),
            before: Some(178.0),
            change: Some(0.0),
            ..Measure::default()
        },
        Measure {
            name: "Retention".into(),
            note: Some("not measured by week"),
            ..Measure::default()
        },
    ];
    let html = page(&d, Some(&[]));
    let numbers = part(&html, "id=\"dg-numbers\"", "</section>");
    assert!(
        numbers.contains("No change") && !numbers.contains("+0"),
        "{numbers}"
    );
    assert!(numbers.contains("not measured by week"), "{numbers}");
    assert_eq!(numbers.matches("dg-value").count(), 1, "{numbers}");
}

#[test]
fn a_share_link_shows_the_numbers_and_nothing_of_the_team() {
    let mut d = week();
    d.for_share();
    let html = render_shared(|| {
        digest(
            &P,
            &DigestView {
                digest: &d,
                quotes: None,
                email: DigestEmail::Nothing,
            },
        )
    })
    .into_string();
    for has in ["Sessions with errors", "v2.5", "Dead clicks", "Digest"] {
        assert!(html.contains(has), "{has}: {html}");
    }
    for never in [
        "Sort reports?",
        "To decide",
        "What people said",
        "secret-flag",
        "Checkout fails",
        "Acme",
        "/checkout",
        "/p/p1",
        "<form",
        "<script",
        "<select",
    ] {
        assert!(!html.contains(never), "{never}: {html}");
    }
}

#[test]
fn what_was_not_read_says_so_and_an_empty_week_is_not_a_good_one() {
    let quiet = page(&Digest::default(), Some(&[]));
    let decide = part(&quiet, "id=\"dg-decide\"", "</section>");
    assert!(decide.contains("Nothing waits for you.") && decide.contains("Not analysed yet"));
    assert!(quiet.contains("Nobody sent feedback this week."));
    assert!(quiet.contains("No release and no flag changed this week."));

    let lost = [
        "the decisions waiting",
        "the feedback",
        "the flags changed",
        "the performance",
        "the struggles",
        "the accounts",
        "who came and who left",
    ];
    let d = Digest {
        unread: lost.map(str::to_owned).to_vec(),
        ..Digest::default()
    };
    let html = page(&d, None);
    for has in [
        "The decisions could not be read now.",
        "The feedback could not be read now.",
        "The texts could not be read now.",
        "Could not be read now: the flags changed.",
        "Could not be read now: the performance.",
    ] {
        assert!(html.contains(has), "{has}: {html}");
    }
    assert_eq!(html.matches("They could not be read now.").count(), 2);
    assert!(html.contains("It could not be read now."));
    assert!(!html.contains("Nothing waits") && !html.contains("Nobody sent feedback"));
}

#[test]
fn the_email_is_the_readers_own_choice_or_says_why_there_is_none() {
    let d = week();
    let with = |email: DigestEmail| {
        let view = DigestView {
            digest: &d,
            quotes: Some(&[]),
            email,
        };
        digest(&P, &view).into_string()
    };
    for (on, sends, word) in [(false, "on", "Off"), (true, "off", "On")] {
        let html = with(DigestEmail::Choice(on));
        let form = part(&html, "<form class=\"dg-email\"", "</form>");
        assert!(form.contains("method=\"post\" action=\"/p/p1/digest/email\""));
        assert!(form.contains(&format!("name=\"email\" value=\"{sends}\"")));
        assert!(form.contains(&format!("role=\"switch\" aria-checked=\"{on}\"")));
        assert!(form.contains(&format!("<strong>{word}</strong>")), "{form}");
    }
    for (email, says) in [
        (DigestEmail::ToSet("set the server"), "set the server."),
        (DigestEmail::NoSender, "no address to send from"),
        (DigestEmail::Nobody, "sign in as yourself"),
        (
            DigestEmail::BySettings,
            "Sent to you by the server's settings.",
        ),
        (DigestEmail::Unread, "could not be read now"),
    ] {
        let html = with(email);
        assert!(html.contains(says), "{says}: {html}");
        assert!(!html.contains("/digest/email"), "{says}");
    }
    assert!(!with(DigestEmail::Nothing).contains("dg-email"));
}
