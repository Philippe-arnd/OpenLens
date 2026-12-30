//! The Focus board's Outcomes tiles (#616, #613), split from `tests.rs`
//! to keep each file under 1000 lines (#307).

use super::tests::{between, full, page, project, shared_page};
use super::*;

/// One tile of the outcomes (#616), found by its definition's label.
fn outcome<'a>(html: &'a str, label: &str) -> &'a str {
    between(html, r#"id="out-h""#, "</section>")
        .split(r#"<div class="kpi-slot">"#)
        .find(|t| t.contains(&format!("Definition: {label}\"")))
        .unwrap_or_else(|| panic!("no {label} tile: {html}"))
}

/// #613: on a window, Reach's headline is the window's active users, not
/// today's partial day, which comes second and says so.
#[test]
fn reach_counts_the_window_and_today_comes_second() {
    let mut b = full();
    b.users.dau = 3;
    b.users.known = 300;
    b.roles = vec![
        openlens_engine::RoleUsers {
            role: Some("member".into()),
            users: 115,
        },
        openlens_engine::RoleUsers {
            role: None,
            users: 7,
        },
    ];
    let window = b.window.as_ref().unwrap().current.users;
    assert_ne!(
        window, b.users.dau,
        "the two must differ to tell them apart"
    );
    let html = page(&b);
    let reach = outcome(&html, "Active users");
    let headline = between(reach, r#"class="kpi-value""#, "</div>");
    assert!(
        headline.ends_with(&format!(">{}", compact(window))),
        "{headline}"
    );
    assert!(
        !headline.ends_with(&format!(">{}", compact(b.users.dau))),
        "{headline}"
    );
    assert!(
        reach.contains(&format!("{} today, so far", compact(b.users.dau))),
        "{reach}"
    );
    assert!(
        reach.contains(&format!("of {} known", compact(b.users.known))),
        "{reach}"
    );
    // The role split names the roles, not the users without one.
    assert!(
        reach.contains("member: 115") && !reach.contains(": 7"),
        "{reach}"
    );
    // The v3 tile (#1059): its label, no question above it, and its
    // curve last.
    assert!(!reach.contains("Reach"), "no eyebrow: {reach}");
    assert!(reach.contains(r#"<svg class="spl""#), "{reach}");
}

/// A tile that compares with nothing shows no arrow (#616): Retention
/// says its numbers, Speed its grade against the public threshold.
#[test]
fn a_tile_without_a_comparison_shows_no_delta() {
    let mut b = full();
    let churn = openlens_engine::ChurnLine {
        window: 14,
        active_at_start: 185,
        churned_recent: 41,
        median_days: Some(19),
        ..openlens_engine::ChurnLine::default()
    };
    b.churn = Some(churn.clone());
    b.vitals = vec![openlens_engine::Vital {
        name: "LCP".into(),
        p75: 4800.0,
        rating: "poor".into(),
        samples: 121,
    }];
    let html = page(&b);
    let retention = outcome(&html, "Churn rate");
    assert!(!retention.contains(r#"class="delta "#), "{retention}");
    assert!(
        retention.contains(&pct(churn.rate().unwrap())),
        "{retention}"
    );
    assert!(
        retention.contains(&format!(
            "half are gone by day {}",
            churn.median_days.unwrap()
        )),
        "{retention}"
    );
    let speed = outcome(&html, "Largest paint p75");
    let good = openlens_engine::vitals_guide("LCP").unwrap().good;
    assert!(!speed.contains(r#"class="delta "#), "{speed}");
    assert!(
        speed.contains(&format!("good ≤ {} s", good / 1000.0)),
        "{speed}"
    );
    assert!(speed.contains(r#"class="status bad""#), "graded: {speed}");
    // With nothing measured, a tile says so instead of a zero.
    b.churn = None;
    b.vitals.clear();
    let html = page(&b);
    for label in ["Churn rate", "Largest paint p75"] {
        let tile = outcome(&html, label);
        assert!(!tile.contains(r#"class="delta "#), "{tile}");
        assert!(tile.contains("—") && !tile.contains(">0%"), "{tile}");
    }
}

/// Revenue is a sixth tile, and only when there is revenue (#616).
#[test]
fn revenue_gets_a_tile_only_when_there_is_revenue() {
    let b = full();
    let without = page(&b);
    let r = openlens_engine::Revenue {
        totals: vec![openlens_engine::Money {
            currency: "EUR".into(),
            total: 1200.0,
            orders: 30,
            payers: 12,
            per_active_user: 8.3,
        }],
        ..openlens_engine::Revenue::default()
    };
    let with = board(&project(), &b, &Filters::default(), "h", Some(&r), &[]).into_string();
    let slots = |html: &str| {
        between(html, r#"id="out-h""#, "</section>")
            .matches(r#"class="kpi-slot""#)
            .count()
    };
    assert_eq!(slots(&with), slots(&without) + 1);
    assert!(!between(&without, r#"id="out-h""#, "</section>").contains("/revenue"));
    let tile = outcome(&with, "Revenue");
    assert!(tile.contains("/p/p1/revenue?"), "{tile}");
    assert!(tile.contains(&money(1200.0, "EUR")), "{tile}");
}

/// Each outcome opens its page, the board's filters carried along.
#[test]
fn each_outcome_opens_its_page_with_the_board_filters() {
    let f = Filters {
        role: Some("admin".into()),
        ..Filters::default()
    };
    let html = board(&project(), &full(), &f, "h", None, &[]).into_string();
    let tiles = between(&html, r#"id="out-h""#, "</section>");
    for path in ["/audience", "/features", "/churn", "/errors", "/pages"] {
        let href = detail_url("p1", path, &f).replace('&', "&amp;");
        assert!(
            tiles.contains(&format!(r#"href="{href}""#)),
            "{path}: {tiles}"
        );
    }
}

/// #623: the Quality tile's second line is the server side of the same
/// window, and says when there is none rather than a zero.
#[test]
fn quality_adds_the_share_of_server_requests_answered_5xx() {
    let mut b = full();
    b.server = Some(openlens_engine::board_backend::ServerLine {
        requests: 2_000,
        errors: 14,
        ..Default::default()
    });
    let html = page(&b);
    let quality = outcome(&html, "Sessions with errors");
    assert!(
        quality.contains(&format!(
            "{} of server requests answered 5xx",
            pct(14.0 / 2_000.0)
        )),
        "{quality}"
    );
    // No server stats in the window: one line says so, no number.
    b.server = Some(Default::default());
    let html = page(&b);
    let quality = outcome(&html, "Sessions with errors");
    assert!(
        quality.contains("No server request stats") && !quality.contains("answered 5xx"),
        "{quality}"
    );
}

/// #1118, #1147: the mood check's tile gives the net score with its range
/// and its answers whatever their number, and the difference with its own
/// range, never called good or bad; no tile when nobody was asked.
#[test]
fn how_people_feel_shows_its_range_whatever_the_number_of_answers() {
    use openlens_engine::mood_score::{Answers, MoodScore};
    let mut b = full();
    assert!(
        !page(&b).contains("How people feel"),
        "nobody asked: no tile"
    );
    b.mood = MoodScore::of(
        Answers {
            levels: [1, 2, 3],
            shown: 12,
        },
        Answers::default(),
    );
    let html = page(&b);
    let few = outcome(&html, "How people feel");
    assert!(few.contains("+33") && few.contains("6 answers"), "{few}");
    assert!(few.contains("range −"), "{few}");
    assert!(few.contains("50% of those asked answered"), "{few}");
    b.mood = MoodScore::of(
        Answers {
            levels: [2, 4, 24],
            shown: 40,
        },
        Answers {
            levels: [20, 6, 4],
            shown: 40,
        },
    );
    let html = page(&b);
    let told = outcome(&html, "How people feel");
    assert!(told.contains("+73") && told.contains("range +"), "{told}");
    assert!(told.contains("30 answers"), "{told}");
    assert!(
        told.contains("delta flat") && told.contains("was −53; the difference is +"),
        "{told}"
    );
    // Every answer the same: the range is still a range.
    b.mood = MoodScore::of(
        Answers {
            levels: [0, 0, 12],
            shown: 12,
        },
        Answers::default(),
    );
    let html = page(&b);
    let all = outcome(&html, "How people feel");
    assert!(all.contains("+100") && all.contains("to +100"), "{all}");
    assert!(!all.contains("range +100 to"), "{all}");
}

/// With anonymous users, the users of a day are those of today or of
/// yesterday: the tile does not call yesterday's "today" (D-322).
#[test]
fn the_users_of_a_day_say_which_day_with_anonymous_users() {
    let mut b = full();
    b.users.dau = 900;
    let said = |b: &Board| {
        let html = page(b);
        let reach = outcome(&html, "Active users");
        [
            reach.contains("900 today, so far"),
            reach.contains("900 on the fuller of today and yesterday"),
        ]
    };
    assert_eq!(said(&b), [true, false]);
    b.population = Some(openlens_engine::population::Population {
        people: Some(5),
        share_of_daily_users: None,
        note: "Based on them.".into(),
    });
    assert_eq!(said(&b), [false, true]);
}

/// What comes from fewer than 3 people measured in detail tells about them:
/// a share link leaves it out and says why. The app's own team sees it.
#[test]
fn a_share_link_tells_nothing_about_one_or_two_people() {
    let goal = |label: &str| openlens_engine::commands::in_flight::GoalProgress {
        label: label.into(),
        share: true,
        baseline: 0.1,
        target: 0.4,
        deadline: "2027-03-31".into(),
        current: Some(0.5),
        status: Some("open".into()),
    };
    let mut b = full();
    b.users.known = 2;
    b.roles = vec![openlens_engine::RoleUsers {
        role: Some("nurse".into()),
        users: 1,
    }];
    b.visitors = Some(openlens_engine::visitors::Visitors {
        sessions: 30,
        bounces: 6,
        pages: Vec::new(),
        channels: vec![openlens_engine::visitors::VisitorRow {
            value: "search".into(),
            sessions: 30,
            visitors: 20,
            bounces: 6,
            signed_up: 1,
            ..Default::default()
        }],
    });
    b.in_flight.goals = vec![goal("Stickiness (DAU ÷ MAU)"), goal("Monthly active users")];
    let of = |people: Option<i64>| {
        let mut b = b.clone();
        b.population = Some(openlens_engine::population::Population {
            people,
            share_of_daily_users: None,
            note: "Based on them.".into(),
        });
        b
    };
    let theirs = [
        "2 known in detail",
        "nurse: 1",
        "Churn rate",
        "Signup rate",
        "Stickiness",
        "Based on them.",
    ];
    let why = "so this shared page leaves out the numbers that come from them alone";
    for people in [Some(0), Some(1), Some(2), None] {
        let html = shared_page(&of(people));
        for gone in theirs {
            assert!(!html.contains(gone), "{people:?}, {gone}: {html}");
        }
        assert!(html.contains(why), "{people:?}: {html}");
        // Everybody makes these.
        for kept in [">search<", "Task completion", "Monthly active users"] {
            assert!(html.contains(kept), "{people:?}, {kept}: {html}");
        }
        assert!(html.contains("2 goals") && html.contains("And 1 more."));
    }
    for html in [shared_page(&of(Some(3))), page(&of(Some(1)))] {
        for kept in theirs {
            assert!(html.contains(kept), "{kept}: {html}");
        }
        assert!(!html.contains(why), "{html}");
    }
}

/// With anonymous users, 1.43 users a day then 1.57 are shown as 1 and 2:
/// 10% more, and not 100%.
#[test]
fn reach_moves_as_its_averages_did_before_they_were_rounded() {
    let mut b = full();
    let w = b.window.as_mut().unwrap();
    w.current.users = 2;
    w.previous.as_mut().unwrap().users = 1;
    let moved = |b: &Board| outcome(&page(b), "Active users").to_owned();
    assert!(moved(&b).contains("+100%"), "{}", moved(&b));
    b.window.as_mut().unwrap().users_change = Some(0.1);
    let reach = moved(&b);
    assert!(
        reach.contains("+10%") && !reach.contains("+100%"),
        "{reach}"
    );
}
