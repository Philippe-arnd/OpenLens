//! The first card of Home (#1314): the four measures, the chart of the one
//! chosen, and what explains it.

use super::tests::{between, full, page, project, shared_page};
use super::*;
use openlens_engine::churn::{ChurnDay, Daily, LastPlace, State};
use openlens_engine::goals::{GoalStanding, Standing};
use openlens_engine::performance::{Performance, PerformanceDay, Visits, VitalVisits};
use openlens_engine::use_shape::Growth;
use openlens_engine::{BoardWindow, ChurnLine, ErrorFact, Movement, TopError, TopErrors};

const KEYS: [&str; 4] = ["people", "churn", "errors", "performance"];

fn visits(good: i64, visits: i64) -> Visits {
    Visits {
        visits,
        good,
        share: (visits > 0).then_some(good as f64 / visits as f64),
        share_range: None,
    }
}

fn churned(gone: i64) -> ChurnDay {
    ChurnDay {
        day: "2026-11-18".into(),
        active_at_start: 200,
        churned: gone,
        churn_rate: Some(gone as f64 / 200.0),
        churn_rate_range: None,
    }
}

/// [`full`], with what explains each measure.
pub(super) fn explained() -> Board {
    let mut b = full();
    b.movement = Some(Movement {
        people: Growth {
            from: "2026-11-09".into(),
            to: "2026-11-18".into(),
            active: 144,
            before: 150,
            new: 20,
            back: 9,
            stayed: 115,
            left: 35,
            change: -6,
            quick_ratio: None,
        },
        note: None,
    });
    b.churn = Some(ChurnLine {
        window: 14,
        daily: Some(Daily {
            state: State::Counted,
            days: vec![churned(30), churned(26)],
            before: vec![churned(40), churned(36)],
            places: vec![LastPlace {
                feature: Some("export".into()),
                name: "Export".into(),
                people: 13,
                share: 0.5,
                share_stayed: Some(0.1),
            }],
            ..Daily::default()
        }),
        ..ChurnLine::default()
    });
    b.top_errors = Some(TopErrors {
        sessions: 198,
        groups: vec![TopError {
            fingerprint: "f1".into(),
            message: "<b> is not a function.".into(),
            place: "Checkout".into(),
            sessions: 90,
            fact: Some(ErrorFact::NewIn {
                release: "v2".into(),
            }),
        }],
    });
    b.performance = Some(Performance {
        now: visits(300, 400),
        before: Some(visits(260, 400)),
        vitals: vec![VitalVisits {
            name: "LCP",
            visits: visits(320, 400),
            p75: Some(2100.0),
        }],
        daily: b
            .curves
            .as_ref()
            .unwrap()
            .series
            .iter()
            .map(|d| PerformanceDay {
                day: d.day.clone(),
                visits: visits(15, 20),
            })
            .collect(),
    });
    b
}

fn goal(kpi: &str, standing: Standing) -> GoalStanding {
    GoalStanding {
        kpi: kpi.into(),
        label: kpi.into(),
        goal: "g1".into(),
        value: 0.33,
        range: Some(openlens_engine::ranges::Range {
            low: 0.3,
            high: 0.37,
        }),
        target: 0.35,
        higher_is_better: false,
        deadline: "2027-03-31".into(),
        standing,
    }
}

/// The page with `m` in its address.
fn opened(b: &Board, m: Option<&str>) -> String {
    board(&project(), b, &Filters::default(), "h", m).into_string()
}

/// The tile of the measure `key`.
fn tile<'a>(html: &'a str, key: &str) -> &'a str {
    between(html, &format!(r#"for="m-{key}""#), "</label>")
}

/// The panel of the measure `key`.
fn panel<'a>(html: &'a str, key: &str) -> &'a str {
    between(html, &format!(r#"id="p-{key}""#), "</section>")
}

/// Four radio buttons of one group, so the arrow keys move between them, and
/// a panel for each in the page: the stylesheet shows that of the checked
/// one.
#[test]
fn each_tile_shows_its_panel_without_a_script() {
    let html = page(&explained());
    assert_eq!(html.matches(r#"type="radio" id="m-"#).count(), KEYS.len());
    for key in KEYS {
        assert!(tile(&html, key).contains(r#"name="m""#), "{key}");
        assert!(panel(&html, key).contains(r#"class="mchart"#), "{key}");
        let rule = format!(".measures:has(#m-{key}:checked) > #p-{key}");
        assert!(crate::CSS.contains(&rule), "{rule}");
    }
}

/// `?m=` opens one; any other word opens the first.
#[test]
fn the_address_opens_a_measure() {
    let b = explained();
    let checked = |m| {
        let html = opened(&b, m);
        let all = KEYS.map(|k| tile(&html, k).contains(" checked"));
        assert_eq!(all.iter().filter(|c| **c).count(), 1, "{m:?}");
        KEYS[all.iter().position(|c| *c).unwrap()]
    };
    for key in KEYS {
        assert_eq!(checked(Some(key)), key);
    }
    for other in [None, Some("mood"), Some("")] {
        assert_eq!(checked(other), KEYS[0], "{other:?}");
    }
}

/// A tile says its number and the one before.
#[test]
fn a_tile_has_its_number_and_the_one_before() {
    let b = explained();
    let html = page(&b);
    let w = b.window.as_ref().unwrap();
    let before = w.previous.as_ref().unwrap();
    for (key, now, was) in [
        ("people", compact(w.current.users), compact(before.users)),
        ("churn", pct(0.13), pct(0.18)),
        (
            "errors",
            pct(b.sessions.error_rate),
            pct(before.sessions.error_rate),
        ),
        ("performance", pct(0.75), pct(0.65)),
    ] {
        let t = tile(&html, key);
        assert!(t.contains(&format!(">{now}</strong>")), "{key}: {t}");
        assert!(t.contains(&format!("{was} before")), "{key}: {t}");
    }
}

/// The colour is the goal's, as the engine says it: none without a goal.
#[test]
fn the_colour_is_that_of_the_standing() {
    let classes = [
        Standing::None,
        Standing::Better,
        Standing::Close,
        Standing::Worse,
    ]
    .map(|s| {
        let mut b = explained();
        b.goal_standings = vec![goal("error_rate", s)];
        let html = page(&b);
        let class = crate::draw::Tone::from(s).class();
        assert!(html.contains(&format!(r#"class="mtile {class}" for="m-errors""#)));
        assert!(panel(&html, "errors").contains(&format!("mchart {class}")));
        // Its three neighbours have no goal.
        let none = crate::draw::Tone::from(Standing::None).class();
        assert!(html.contains(&format!(r#"class="mtile {none}" for="m-people""#)));
        class
    });
    for (i, c) in classes.iter().enumerate() {
        assert!(!classes[i + 1..].contains(c), "{classes:?}");
    }
}

/// The goal in words is behind the ⓘ of the panel, with the range.
#[test]
fn the_goal_is_said_in_words() {
    let mut b = explained();
    b.goal_standings = vec![goal("error_rate", Standing::Close)];
    let html = page(&b);
    let about = between(&html, r#"id="about-errors""#, "</span>");
    for said in [
        "Goal: ",
        "or less. Now ",
        ", between ",
        "too close to call.",
    ] {
        assert!(about.contains(said), "{said}: {about}");
    }
    let none = between(&html, r#"id="about-people""#, "</span>");
    assert!(none.contains("No goal set. Set one to see"), "{none}");
    // A shared page offers nothing to set.
    let shared = shared_page(&b);
    assert!(!shared.contains("Set one"), "{shared}");
}

/// What explains each measure stands under its chart.
#[test]
fn each_panel_explains_its_measure() {
    let html = page(&explained());
    let people = panel(&html, "people");
    for said in ["New", "+20", "Back", "+9", "Left", "−35"] {
        assert!(people.contains(said), "{said}: {people}");
    }
    let churn = panel(&html, "churn");
    assert!(churn.contains("Export") && churn.contains("Of those who stayed, "));
    let errors = panel(&html, "errors");
    assert!(errors.contains("Checkout") && errors.contains("New in v2"));
    assert!(errors.contains("&lt;b&gt; is not") && !errors.contains("<b> is not"));
    let performance = panel(&html, "performance");
    assert!(performance.contains("Loading") && performance.contains("for 3 visits in 4"));
}

/// Each panel leads to its page with the filters of this one.
#[test]
fn the_links_keep_the_filters() {
    let f = Filters {
        role: Some("admin".into()),
        ..Filters::default()
    };
    let html = board(&project(), &explained(), &f, "h", None).into_string();
    for (key, path) in KEYS
        .into_iter()
        .zip(["/audience", "/churn", "/errors", "/pages"])
    {
        let href = detail_url("p1", path, &f).replace('&', "&amp;");
        let p = panel(&html, key);
        assert!(p.contains(&format!(r#"href="{href}""#)), "{href}: {p}");
    }
}

/// A shared page has the measures, and no link nor any text of an error.
#[test]
fn a_shared_page_has_the_measures_without_a_link() {
    let html = shared_page(&explained());
    for key in KEYS {
        assert!(!panel(&html, key).contains("<a "), "{key}");
    }
    for private in ["Checkout", "is not a function"] {
        assert!(!html.contains(private), "{private}: {html}");
    }
}

/// A rate made from one or two people tells about them: a share link leaves
/// it out and says why. The people of the project see it.
#[test]
fn a_shared_page_tells_nothing_about_one_or_two_people() {
    let of = |people: Option<i64>| Board {
        population: Some(openlens_engine::population::Population {
            people,
            share_of_daily_users: None,
            note: "Based on them.".into(),
        }),
        ..explained()
    };
    let theirs = [r#"id="m-churn""#, "First visit in these", "Based on them."];
    let why = "so this shared page leaves out the numbers that come from them alone";
    for people in [Some(0), Some(1), Some(2), None] {
        let html = shared_page(&of(people));
        for gone in theirs {
            assert!(!html.contains(gone), "{people:?}, {gone}: {html}");
        }
        assert!(html.contains(why), "{people:?}: {html}");
        // Everybody makes these.
        for kept in ["people", "errors", "performance"] {
            assert!(!tile(&html, kept).is_empty(), "{people:?}, {kept}");
        }
    }
    for html in [shared_page(&of(Some(3))), page(&of(Some(1)))] {
        for kept in theirs {
            assert!(html.contains(kept), "{kept}: {html}");
        }
        assert!(!html.contains(why), "{html}");
    }
}

/// The head says the days of the window in the reader's zone, and today
/// apart.
#[test]
fn the_head_says_the_days_read() {
    let mut b = explained();
    b.today = Some(openlens_engine::Today {
        day: "2026-11-19".into(),
        users: 41,
    });
    b.window = Some(BoardWindow {
        // Midnight in Tokyo is the day before in UTC.
        since: "2026-10-31 15:00".into(),
        until: Some("2026-11-18 15:00".into()),
        days: 18,
        label: "Last 18 days".into(),
        ..BoardWindow::default()
    });
    let head = |tz: &str| {
        let f = Filters {
            tz: tz.into(),
            ..Filters::default()
        };
        let html = board(&project(), &b, &f, "h", None).into_string();
        between(&html, r#"<div class="heading">"#, "</p>").to_owned()
    };
    let said = |a, z| crate::page_head::days_read(a, z);
    let tokyo = head("Asia/Tokyo");
    assert!(tokyo.contains(&said("2026-11-01", "2026-11-18")), "{tokyo}");
    assert!(tokyo.contains("41 people so far today."), "{tokyo}");
    let utc = head("UTC");
    assert!(utc.contains(&said("2026-10-31", "2026-11-18")), "{utc}");
}

/// A period too long for a point a day says so, and keeps its numbers.
#[test]
fn a_long_period_has_no_curve_and_says_why() {
    let mut b = explained();
    b.curves = None;
    if let Some(w) = b.window.as_mut() {
        w.days = 90;
    }
    let html = page(&b);
    let errors = panel(&html, "errors");
    assert!(errors.contains("up to 31 days"), "{errors}");
    assert!(tile(&html, "errors").contains(&pct(b.sessions.error_rate)));
}

/// How much of the app OpenLens sees is behind the ⓘ of the page.
#[test]
fn the_share_seen_is_behind_the_info_of_the_page() {
    use openlens_engine::capture_coverage::{CaptureCoverage, Seen};
    let mut b = explained();
    assert!(!page(&b).contains(r#"id="page-about""#));
    b.capture_coverage = Some(CaptureCoverage {
        seen: Seen {
            served: 100,
            reported: 70,
            matched: 70,
            share: Some(0.7),
            share_range: None,
        },
        ..CaptureCoverage::default()
    });
    let html = page(&b);
    let about = between(&html, r#"id="page-about""#, "</span>");
    assert!(about.contains("70%") && about.contains("not corrected"));
}
