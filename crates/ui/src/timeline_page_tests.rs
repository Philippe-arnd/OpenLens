#![allow(clippy::unwrap_used)]
use super::*;
use crate::FromHome;
use openlens_engine::{CurveDay, UnreadReason};

const TODAY: &str = "2026-12-28";
static LOST: FromHome<Board> = FromHome::Unread(UnreadReason::Memory);

fn mark(day: &str, what: What, text: &str) -> Mark {
    Mark {
        day: day.into(),
        text: text.into(),
        what,
        ..Mark::default()
    }
}

fn view<'a>(marks: &'a [Mark], show: Option<&str>) -> TimelineView<'a> {
    TimelineView {
        marks,
        releases_unread: false,
        home: &LOST,
        since: None,
        show: TimelineShow::parse(show),
        days: 28,
        me: "me",
        admin: false,
        today: TODAY,
        pending: None,
    }
}

fn html(v: &TimelineView<'_>) -> String {
    let p = ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    };
    timeline(&p, v).into_string()
}

/// One of each, an open alert and a closed one.
fn each() -> Vec<Mark> {
    vec![
        Mark {
            release: Some("v2".into()),
            better_worse: Some((3, 1)),
            link: Some("/p/d/releases#release-v2".into()),
            ..mark("2026-12-20", What::Release, "Release v2 first seen")
        },
        Mark {
            open: true,
            ..mark("2026-12-18", What::Alert, "App down")
        },
        Mark {
            ends: Some("2026-12-12".into()),
            ..mark("2026-12-10", What::Alert, "Traffic stopped")
        },
        mark("2026-12-09", What::Survey, "Survey useful changed"),
        mark("2026-12-08", What::Map, "Feature map version 3"),
        mark("2026-12-07", What::Flag, "Flag beta changed"),
        mark("2026-12-06", What::Goal, "A goal was set"),
        Mark {
            id: Some(7),
            by: Some("Ann".into()),
            author_id: Some("ann".into()),
            ..mark("2026-12-05", What::Note, "Pricing page shipped")
        },
    ]
}

#[test]
fn only_an_open_alert_is_in_colour() {
    let marks = each();
    let h = html(&view(&marks, None));
    assert_eq!(h.matches("class=\"tl-line open\"").count(), 1, "{h}");
    let open = h.split("class=\"tl-line open\"").nth(1).unwrap();
    let open = open.split("tl-type").next().unwrap();
    assert!(open.contains("App down") && open.contains("Still open"));
    assert!(h.contains("Until <time datetime=\"2026-12-12\">12 December</time>"));
    assert!(!h.contains(" style="), "{h}");
}

#[test]
fn the_filters_are_links_and_no_entry_is_out_of_reach() {
    let marks = each();
    let list = |show| {
        let h = html(&view(&marks, show));
        h.split("id=\"changes\"").nth(1).unwrap().to_owned()
    };
    let alerts = list(Some("alerts"));
    assert!(alerts.contains("App down") && alerts.contains("Traffic stopped"));
    assert!(!alerts.contains("Release v2"), "{alerts}");
    let flags = list(Some("flags"));
    for said in ["Flag beta", "Survey useful", "Feature map version 3"] {
        assert!(flags.contains(said), "{said}: {flags}");
    }
    let notes = list(Some("notes"));
    assert!(notes.contains("Pricing page") && notes.contains("A goal was set"));
    assert!(list(Some("releases")).contains("Release v2"));
    let all = list(Some("something else"));
    for m in &marks {
        assert!(all.contains(&m.text), "{}", m.text);
        let mut kinds = TimelineShow::EACH.into_iter().skip(1);
        assert!(kinds.any(|s| s.has(m.what)), "{}", m.text);
    }
    assert!(all.contains("href=\"/p/d/timeline?show=alerts\""), "{all}");
}

#[test]
fn a_release_says_its_counts_when_they_are_known() {
    let mut marks = each();
    let known = html(&view(&marks, None));
    assert!(known.contains("3 measures better, 1 worse"), "{known}");
    marks[0].better_worse = None;
    let unknown = html(&view(&marks, None));
    assert!(!unknown.contains("measures better"), "{unknown}");
    assert_eq!(changes((1, 0)), "1 measure better");
    assert_eq!(changes((0, 2)), "2 measures worse");
    assert_eq!(changes((0, 0)), "No measure clearly better or worse");
}

#[test]
fn show_more_goes_back_to_ninety_days_and_skips_an_empty_step() {
    let old = |day: &str| mark(day, What::Flag, &format!("Changed on {day}"));
    // 20, 40 and 85 days ago, then an open alert that is older than all.
    let marks = [
        old("2026-12-08"),
        old("2026-11-18"),
        old("2026-10-04"),
        Mark {
            open: true,
            ..mark("2026-08-01", What::Alert, "App down")
        },
    ];
    let page = |days: i64, marks: &[Mark]| {
        html(&TimelineView {
            days,
            ..view(marks, None)
        })
    };
    let first = page(28, &marks);
    assert!(first.contains("on 2026-12-08") && !first.contains("on 2026-11-18"));
    assert!(first.contains("App down"), "an open alert is always there");
    assert!(first.contains("days=56#changes"), "{first}");
    let second = page(56, &marks);
    assert!(second.contains("on 2026-11-18") && second.contains("days=90#changes"));
    let last = page(90, &marks);
    assert!(last.contains("on 2026-10-04") && !last.contains("Show more"));
    assert!(last.contains("That is all of the last 90 days."));
    let far = page(28, &[old("2026-10-04")]);
    assert!(far.contains("Nothing here in the last 28 days."), "{far}");
    assert!(far.contains("days=90#changes"), "{far}");
    assert_eq!(timeline_days(Some("56")), 56);
    for other in [None, Some("57"), Some("-1"), Some("x")] {
        assert_eq!(timeline_days(other), 28);
    }
}

#[test]
fn the_months_come_newest_first_with_the_year_of_another_one() {
    // Given out of order.
    let marks = [
        mark("2025-12-30", What::Note, "Old"),
        mark("2026-01-05", What::Note, "New"),
    ];
    let h = html(&TimelineView {
        today: "2026-01-10",
        ..view(&marks, None)
    });
    let (new, old) = (
        h.find("<h3>January</h3>").unwrap(),
        h.find("<h3>December 2025</h3>").unwrap(),
    );
    assert!(new < old, "{h}");
}

#[test]
fn the_curve_has_the_days_before_and_the_releases_and_the_list_does_without_it() {
    let marks = each();
    let lost = html(&view(&marks, None));
    assert!(lost.contains("Active people: could not be read now"));
    assert!(lost.contains("Pricing page shipped"));
    let day = |day: &str, users: i64| CurveDay {
        day: day.into(),
        users,
        ..CurveDay::default()
    };
    let home = |users: i64| {
        let days = ["2026-12-18", "2026-12-19", "2026-12-20", "2026-12-21"];
        FromHome::Read(Box::new(Board {
            curves: Some(Curves {
                days: 2,
                series: days.map(|d| day(d, users)).to_vec(),
                features: Vec::new(),
            }),
            ..Board::default()
        }))
    };
    let (some, none) = (home(12), home(0));
    let page = |home: &FromHome<Board>| {
        html(&TimelineView {
            home,
            ..view(&marks, None)
        })
    };
    let h = page(&some);
    assert!(h.contains("2 days before"), "{h}");
    let chart = h.split("tl-people-h").nth(2).unwrap();
    let chart = chart.split("id=\"changes\"").next().unwrap();
    assert!(chart.contains(">v2<"), "the release is on its day: {chart}");
    assert!(page(&FromHome::BeingCounted).contains("Active people: being counted."));
    assert!(page(&none).contains("Nobody was active in these days."));
}

#[test]
fn a_note_is_deleted_by_its_author_or_an_admin() {
    let marks = each();
    let page = |me: &str, admin: bool| {
        let pending = Pending::parse(Some("delete"), Some("7"));
        html(&TimelineView {
            me,
            admin,
            pending: pending.as_ref(),
            ..view(&marks, Some("notes"))
        })
    };
    for (me, admin, may) in [
        ("ann", false, true),
        ("bob", true, true),
        ("bob", false, false),
    ] {
        let h = page(me, admin);
        assert_eq!(h.contains("Delete this note?"), may, "{me}: {h}");
        assert_eq!(h.contains("/p/d/timeline/7/delete"), may, "{me}");
        assert!(h.contains("By Ann"));
        // Everybody may add one.
        assert!(h.contains("id=\"add-note\""));
    }
}
