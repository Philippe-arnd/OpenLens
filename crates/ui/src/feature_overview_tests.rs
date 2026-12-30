use super::*;
use crate::{Filters, ProjectInfo};
use openlens_engine::feature_health::{self as fh, Measures};
use openlens_engine::frictions::{Before, Example};
use openlens_engine::session_digest::Kind;
use openlens_featuremap::Feature;

const MAP: &str = "features:\n  - key: checkout\n    name: Checkout\n    purpose: Pay for the cart\n    owner: Shop team\n    success: paid\n    entry: { routes: ['/checkout/*'] }\n  - key: help\n    name: Help\n    entry: { routes: ['/help'] }\n";

fn features() -> Vec<Feature> {
    openlens_featuremap::parse(MAP).map.unwrap().features
}

/// A share of 200, against `before` of 200, with its goal and what the
/// engine says of it.
fn share(k: f64, before: f64, against: Option<(f64, bool, Standing)>) -> Measure {
    let range = |low, high| Some(Range { low, high });
    Measure {
        value: Some(k / 200.0),
        before: Some(before / 200.0),
        of: Some(200),
        of_before: Some(200),
        range: range(k / 200.0 - 0.05, k / 200.0 + 0.05),
        change: range((k - before) / 200.0 - 0.07, (k - before) / 200.0 + 0.07),
        standing: against.map_or(Standing::None, |a| a.2),
        against: against.map(|(target, higher_is_better, _)| Against {
            goal: None,
            target,
            higher_is_better,
            deadline: None,
        }),
        daily: vec![Some(k / 200.0); 2],
        daily_before: vec![Some(before / 200.0); 2],
    }
}

fn trend() -> Trend {
    Trend {
        key: "checkout".into(),
        name: "Checkout".into(),
        environment: "production".into(),
        days: vec!["2026-12-03".into(), "2026-12-04".into()],
        days_before: vec!["2026-12-01".into(), "2026-12-02".into()],
        users: Some(Measure {
            value: Some(120.0),
            before: Some(118.0),
            daily: vec![Some(70.0), Some(64.0)],
            daily_before: vec![Some(60.0), Some(61.0)],
            ..Measure::default()
        }),
        share: Some(share(120.0, 118.0, None)),
        finished: Some(share(180.0, 140.0, Some((0.85, true, Standing::Close)))),
        error_sessions: Some(share(40.0, 10.0, Some((0.03, false, Standing::Worse)))),
        performance: Some(share(150.0, 149.0, None)),
        unread: Vec::new(),
    }
}

fn group(sessions: usize, before: Option<(usize, f64)>, interval: Option<(f64, f64)>) -> Group {
    let example = |n: usize| Example {
        session: format!("s{n}"),
        at: "0:42".into(),
        link: format!("https://app.example/p/p1/replays/s{n}?t=42"),
    };
    Group {
        kind: Kind::DeadClick,
        page: Some("/checkout/address".into()),
        page_note: None,
        element: Some("Continue".into()),
        feature: None,
        feature_from: None,
        sessions,
        users: sessions,
        moments: sessions,
        page_sessions: 40,
        share: sessions as f64 / 40.0,
        before: Before {
            sessions: before.map_or(0, |b| b.0),
            share: before.map(|b| b.1),
            page_sessions: 40,
        },
        difference: None,
        interval,
        p: None,
        examples: (1..=3).map(example).collect(),
    }
}

fn health(more: impl FnOnce(&mut FeatureHealth)) -> FeatureHealth {
    let cause = fh::SlowCause {
        part_ms: Some(1300.0),
        load_ms: Some(2900.0),
        ..fh::slow_cause(Some("ttfb"), Some(("server", Some(1300.0))), None)
    };
    let page = |path: &str, p75, good| PageHealth {
        path: path.into(),
        p75,
        performance: Some(openlens_engine::performance::Visits::of(good, 50)),
        ..PageHealth::default()
    };
    let m = Measures {
        pages: vec![
            PageHealth {
                cause: Some(cause),
                ..page("/checkout/address", Some(2900.0), 29)
            },
            PageHealth {
                performance: Some(openlens_engine::performance::Visits::default()),
                ..page("/checkout/thanks", None, 0)
            },
        ],
        roles: vec![fh::RoleUse {
            role: "member".into(),
            users: 33,
            active: 50,
            share: Some(0.66),
        }],
        said: Some(fh::Said {
            total: 14,
            texts: 0,
            rated: 12,
            mean: Some(3.1),
            latest: None,
        }),
        targets: openlens_featuremap::Targets {
            error_free_sessions: Some(0.99),
            ..Default::default()
        },
        errors: fh::Errors {
            sessions: 100,
            with_errors: 33,
            ..fh::Errors::default()
        },
        ..Measures::default()
    };
    let mut h = fh::describe("checkout", "Checkout", "production", m);
    h.frictions_note = Some("the recorded sessions".into());
    h.measures.struggle = Some((40, 12, 9));
    more(&mut h);
    h
}

/// The first page of `feature`, with these parts.
fn page(feature: &Feature, o: &FeatureOverview<'_>) -> String {
    let ctx = openlens_engine::FeatureContext::default();
    crate::feature_page(&FeaturePage {
        p: &ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        },
        feature,
        ctx: &ctx,
        tab: "overview",
        filters: &Filters::default(),
        replays: &[],
        versions: &[],
        prev: None,
        next: None,
        paths: None,
        task_time: None,
        overview: Some(o),
        searches: None,
        ai: None,
    })
    .into_string()
}

fn parts<'a>(
    bar: &'a Board,
    trend: Option<&'a Trend>,
    health: Option<&'a FeatureHealth>,
) -> FeatureOverview<'a> {
    FeatureOverview {
        bar,
        shown: FeatureMeasure::Used,
        trend,
        compared: true,
        at_most: None,
        health,
        waiting: Some(0),
    }
}

/// The tile named `name`, from its opening tag.
fn tile_of<'a>(html: &'a str, name: &str) -> &'a str {
    let at = html
        .find(&format!("<span class=\"mt-name\">{name}<"))
        .unwrap_or_else(|| panic!("no tile {name}: {html}"));
    let start = html[..at].rfind("<a ").unwrap();
    let end = start + html[start..].find("</a>").unwrap();
    &html[start..end]
}

/// The section whose title has the id `id`.
fn section<'a>(html: &'a str, id: &str) -> &'a str {
    let at = html.find(&format!("aria-labelledby=\"{id}\"")).unwrap();
    &html[at..at + html[at..].find("</section>").unwrap()]
}

#[test]
fn a_number_has_the_colour_of_its_goal_and_the_words() {
    let (bar, t, h) = (Board::default(), trend(), health(|_| ()));
    let features = features();
    let mut o = parts(&bar, Some(&t), Some(&h));
    let html = page(&features[0], &o);
    // A missed goal: red, its icon, its words.
    let errors = tile_of(&html, "Sessions with errors");
    assert!(errors.contains("mtile tone-worse"), "{errors}");
    assert!(errors.contains("#i-circle-alert"), "{errors}");
    assert!(errors.contains("worse than the goal"), "{errors}");
    assert!(
        errors.contains("20%") && errors.contains("5.0% before"),
        "{errors}"
    );
    assert!(tile_of(&html, "Finished").contains("tone-close"));
    // Without a goal: blue, and no state.
    let used = tile_of(&html, "Used by");
    assert!(used.contains("mtile tone-use"), "{used}");
    assert!(!used.contains("mt-state"), "{used}");
    // The chart of the first one is open: people a day, its share in words.
    assert!(used.contains("aria-current=\"true\""), "{used}");
    assert!(html.contains("Used by, per day"), "{html}");
    assert!(html.contains("120 of 200 people."), "{html}");
    assert!(html.contains("No clear change, 59% before."), "{html}");
    assert!(html.contains("No goal set."), "{html}");
    // The others open with a link, and keep the filters.
    assert!(
        errors.contains("href=\"/p/p1/features/checkout?env=production&amp;m=errors\""),
        "{errors}"
    );
    o.shown = FeatureMeasure::parse(Some("errors"));
    let html = page(&features[0], &o);
    assert!(html.contains("Sessions with errors, per day"), "{html}");
    assert!(
        html.contains("Goal: 3% or less. Worse than the goal."),
        "{html}"
    );
    assert!(html.contains("+15.0 pts, from 5.0% to 20%."), "{html}");
    assert_eq!(FeatureMeasure::parse(Some("other")), FeatureMeasure::Used);
}

/// The data do not go back far enough: nothing is compared.
#[test]
fn days_that_are_not_all_there_are_not_compared() {
    let (bar, t, h) = (Board::default(), trend(), health(|_| ()));
    let o = FeatureOverview {
        compared: false,
        ..parts(&bar, Some(&t), Some(&h))
    };
    let html = page(&features()[0], &o);
    let used = tile_of(&html, "Used by");
    assert!(!used.contains("before"), "{used}");
    assert!(!html.contains("No clear change, 59%"), "{html}");
}

#[test]
fn what_the_map_does_not_say_has_no_place() {
    let (bar, h) = (Board::default(), health(|h| h.targets.clear()));
    let mut t = trend();
    t.finished = None;
    let features = features();
    let html = page(&features[0], &parts(&bar, Some(&trend()), Some(&h)));
    assert!(
        html.contains("<p class=\"muted\">Pay for the cart. Owner: Shop team.</p>"),
        "{html}"
    );
    // No purpose, no owner: no line, and no end step.
    let html = page(&features[1], &parts(&bar, Some(&t), Some(&h)));
    let head = &html[html.find("class=\"heading\"").unwrap()..];
    let head = &head[..head.find("<section").unwrap()];
    assert!(
        head.contains("<h1>Help</h1>") && !head.contains("<p"),
        "{head}"
    );
    assert!(tile_of(&html, "Finished").contains("No end step"), "{html}");
    // Neither the old summary nor the tag of the missed targets.
    assert!(
        !html.contains("targets missed") && !html.contains(&h.summary),
        "{html}"
    );
}

#[test]
fn each_friction_says_how_it_moved_and_has_its_sessions() {
    let (bar, t) = (Board::default(), trend());
    let h = health(|h| {
        h.frictions = vec![
            group(12, Some((0, 0.0)), Some((0.1, 0.4))),
            group(9, Some((8, 0.2)), Some((-0.1, 0.15))),
            group(8, Some((2, 0.05)), Some((0.02, 0.3))),
            group(3, None, None),
        ];
    });
    let html = page(&features()[0], &parts(&bar, Some(&t), Some(&h)));
    let list = section(&html, "struggle-h");
    assert!(list.contains("Last 14 days"), "{list}");
    let rows: Vec<&str> = list.split("<li>").skip(1).collect();
    assert_eq!(rows.len(), 4, "{list}");
    assert!(rows[0].contains(">New<"), "{}", rows[0]);
    assert!(
        rows[1].contains("No clear change, 20% before"),
        "{}",
        rows[1]
    );
    assert!(
        rows[2].contains("+15.0 pts, from 5.0% to 20%") && rows[2].contains("arrow-up-right"),
        "{}",
        rows[2]
    );
    assert!(rows[3].contains("No recording before"), "{}", rows[3]);
    for n in 1..=3 {
        let to = format!("href=\"/p/p1/replays/s{n}?t=42\"");
        assert!(rows[0].contains(&to), "{}", rows[0]);
    }
    assert!(rows[0].contains("Continue") && rows[0].contains("/checkout/address"));
}

#[test]
fn its_pages_and_its_people_are_numbers() {
    let (bar, t, h) = (Board::default(), trend(), health(|_| ()));
    let html = page(&features()[0], &parts(&bar, Some(&t), Some(&h)));
    let pages = section(&html, "its-pages-h");
    assert!(pages.contains("58%"), "{pages}");
    assert!(
        pages.contains("1.3 s of its 2.9 s loading is the server"),
        "{pages}"
    );
    // A page nobody measured has no share, never 0%.
    let last = &pages[pages.find("/checkout/thanks").unwrap()..];
    assert!(
        last.contains("Not measured") && !last.contains(">0%<"),
        "{last}"
    );
    let who = section(&html, "who-h");
    assert!(who.contains("member") && who.contains("66%"), "{who}");
    // The rating and the count for all; the text for who may read it.
    assert!(
        who.contains("3.1 of 5") && who.contains("from 12 ratings"),
        "{who}"
    );
    assert!(who.contains("Only admins read what users wrote"), "{who}");
    let read = health(|h| {
        let said = h.measures.feedback.as_mut().unwrap();
        said.latest = Some("<b>Continue</b> does nothing".into());
    });
    let html = page(&features()[0], &parts(&bar, Some(&t), Some(&read)));
    let who = section(&html, "who-h");
    assert!(
        who.contains("“&lt;b&gt;Continue&lt;/b&gt; does nothing”"),
        "{who}"
    );
    // Its targets, folded, with those it misses.
    let targets = &html[html.find("its-targets").unwrap()..];
    assert!(targets.contains("1 target missed"), "{targets}");
    assert!(
        targets.contains("Sessions without an error: missed, its target is 99%"),
        "{targets}"
    );
}

/// What cannot be read says so in its own place; the rest is there.
#[test]
fn a_part_that_fails_leaves_the_others() {
    let (bar, h) = (Board::default(), health(|_| ()));
    let features = features();
    let mut t = trend();
    t.error_sessions = None;
    t.unread = vec![Part::ErrorSessions];
    let html = page(&features[0], &parts(&bar, Some(&t), Some(&h)));
    assert!(tile_of(&html, "Sessions with errors").contains(UNREAD));
    assert!(tile_of(&html, "Performance").contains("75%"));

    // None of the numbers: the sections are there.
    let html = page(&features[0], &parts(&bar, None, Some(&h)));
    assert_eq!(html.matches(UNREAD).count(), 4, "{html}");
    assert!(html.contains("This number could not be read right now"));
    assert!(html.contains("3.1 of 5"), "{html}");

    // No health: the numbers are there, and each section says it.
    let whole = trend();
    let o = FeatureOverview {
        waiting: None,
        ..parts(&bar, Some(&whole), None)
    };
    let html = page(&features[0], &o);
    assert!(tile_of(&html, "Used by").contains("60%"), "{html}");
    for words in [
        "The recordings could not be read right now",
        "Its pages could not be read right now",
        "Its people could not be read right now",
        "Its targets could not be read right now",
        "The decisions about it could not be read right now",
    ] {
        assert!(html.contains(words), "{words}: {html}");
    }

    // One part of the health alone.
    let some = health(|h| h.unread = vec![Unread::Roles, Unread::Performance]);
    let html = page(&features[0], &parts(&bar, Some(&t), Some(&some)));
    assert!(section(&html, "its-pages-h").contains("could not be read right now"));
    let who = section(&html, "who-h");
    assert!(who.contains("Its use per role could not be read"), "{who}");
    assert!(who.contains("3.1 of 5"), "{who}");
}

#[test]
fn the_decisions_that_wait_lead_to_next_actions() {
    let (bar, t, h) = (Board::default(), trend(), health(|_| ()));
    let features = features();
    let with = |waiting| {
        let o = FeatureOverview {
            waiting,
            ..parts(&bar, Some(&t), Some(&h))
        };
        page(&features[0], &o)
    };
    let html = with(Some(1));
    let at = html.find("1 decision about Checkout waits").unwrap();
    assert!(html[at..].contains("href=\"/p/p1/actions\">Next actions<"));
    assert!(with(Some(2)).contains("2 decisions about Checkout wait<"));
    assert!(!with(Some(0)).contains("about Checkout wait"));
}

/// The other parts of the page, at the end, each with the filters asked for
/// (#1364), and each with its way back.
#[test]
fn the_other_parts_are_links_at_the_end() {
    let (bar, t, h) = (Board::default(), trend(), health(|_| ()));
    let features = features();
    let html = page(&features[0], &parts(&bar, Some(&t), Some(&h)));
    let more = &html[html.find("id=\"more-h\"").unwrap()..];
    let more = &more[..more.find("</nav>").unwrap()];
    for part in crate::TABS.iter().filter(|t| **t != "overview") {
        let to = format!("/p/p1/features/checkout?tab={part}&amp;env=production");
        assert!(more.contains(&format!("href=\"{to}\"")), "{part}: {more}");
    }
    assert!(more.contains("/p/p1/flows?from=checkout&amp;env=production"));
    assert!(!html.contains("‹ Back to Checkout"), "{html}");
}
