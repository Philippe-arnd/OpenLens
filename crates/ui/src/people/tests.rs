//! The People screens' tests (#550).

#![allow(clippy::unwrap_used)]

use super::*;
use openlens_engine::churn::Stay;
use openlens_engine::{AcquisitionRow, ChurnReport, RetentionRow};

fn project() -> ProjectInfo<'static> {
    ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    }
}

fn goal_row(current: f64) -> GoalRow {
    GoalRow {
        goal: openlens_engine::goals::Goal {
            id: format!("g{current}"),
            kpi: "stickiness".into(),
            target: 10.0,
            up: true,
            deadline: "2027-01-01".into(),
            owner: String::new(),
            baseline: 0.0,
            created: "2026-11-01".into(),
            guardrails: Vec::new(),
            releases: None,
            releases_from: None,
            ended: None,
        },
        label: "Stickiness".into(),
        share: false,
        current: Some(current),
        behind: openlens_engine::goals::Behind::default(),
        standing: openlens_engine::goals::Standing::None,
        gap: Some(10.0 - current),
        projected: None,
        series: Vec::new(),
        status: "open".into(),
        good: false,
        bad: false,
        days_left: 30,
        state: openlens_engine::goals::Status::Open,
        guards: Vec::new(),
        moves: Vec::new(),
        marks: Vec::new(),
        app_outcomes: Vec::new(),
    }
}

/// The part of `html` from `from` to the next `to` after it.
fn part<'a>(html: &'a str, from: &str, to: &str) -> &'a str {
    let rest = &html[html.find(from).unwrap()..];
    &rest[..rest.find(to).unwrap()]
}

/// The widths of the progress bars of a page, in order.
fn bar_widths(html: &str) -> Vec<f64> {
    html.split("<rect class=\"bar\" width=\"")
        .skip(1)
        .map(|s| s[..s.find('"').unwrap()].parse::<f64>().unwrap())
        .collect()
}

/// A past objective keeps its final values as numbers: a share is written
/// as one, a duration is not.
#[test]
fn a_past_objective_writes_its_shares_in_percent() {
    let results = ["bounce_rate", "avg_secs"].map(|kpi| {
        let label = openlens_engine::goals::kpi_info(kpi).0;
        (kpi.to_owned(), label, Some(0.25), 0.5, true)
    });
    let past = openlens_engine::commands::goals::ObjectiveRow {
        objective: openlens_engine::goals::Objective {
            id: "o1".into(),
            title: "Calmer pages".into(),
            goals: Vec::new(),
            start: "2026-01-01".into(),
            end: "2026-03-31".into(),
            archived: Some(openlens_engine::goals::Archived {
                at: "2026-04-01".into(),
                achieved: true,
                results: results.to_vec(),
            }),
        },
        status: "reached".into(),
        good: true,
        bad: false,
        results: Vec::new(),
    };
    let html = render(goals(
        &project(),
        &[],
        &[],
        &[past],
        &[],
        "2027-01-01",
        crate::RowActions::default(),
    ));
    let line = |kpi: &str| {
        let label = openlens_engine::goals::kpi_info(kpi).0;
        part(&html, &format!("{label}: "), "✓").to_owned()
    };
    let share = line("bounce_rate");
    assert!(share.contains("25%") && share.contains("50%"), "{share}");
    assert!(!line("avg_secs").contains('%'), "{html}");
}

#[test]
fn goal_progress_bars_grow_with_progress_and_stay_inside_their_track() {
    // Below the baseline, on the way, at the target, past it.
    let rows: Vec<GoalRow> = [-3.0, 2.0, 5.0, 10.0, 15.0]
        .into_iter()
        .map(goal_row)
        .collect();
    let html = render(goals(
        &project(),
        &rows,
        &[],
        &[],
        &[],
        "2027-01-01",
        crate::RowActions::default(),
    ));
    let track = html.matches("<rect class=\"track\" width=\"100\"").count();
    let widths = bar_widths(&html);
    assert_eq!(widths.len(), rows.len(), "one bar per goal: {html}");
    assert_eq!(track, rows.len(), "each bar has its track");
    for w in widths.windows(2) {
        assert!(
            w[1] >= w[0],
            "a bar never shrinks as progress grows: {widths:?}"
        );
    }
    assert!(widths[2] > widths[1], "more progress, a longer bar");
    assert!(
        widths.iter().all(|w| (0.0..=100.0).contains(w)),
        "{widths:?}"
    );
    assert!(
        widths[0] < widths[3],
        "behind the baseline is shorter than reached"
    );
}

fn churn_page(last_place: Vec<(String, i64, f64, f64)>) -> String {
    churn_with(last_place, Some(Vec::new()))
}

fn churn_with(
    last_place: Vec<(String, i64, f64, f64)>,
    audiences: Option<Vec<Audience>>,
) -> String {
    let c = ChurnReport {
        window: 30,
        last_place,
        ..ChurnReport::default()
    };
    let x = ChurnExtras {
        admin: false,
        churn_event: None,
        exit: Some(Vec::new()),
        audiences,
    };
    render(churn(
        &project(),
        &Board::default(),
        &Filters::default(),
        &c,
        &x,
    ))
}

/// Numbers that are still being counted are said to be, in each card they
/// are for: an empty one would read as nobody (D-390).
#[test]
fn numbers_being_counted_are_not_shown_as_none() {
    use openlens_engine::churn::Counting;
    let page = |counting, counted_to: Option<&str>| {
        let c = ChurnReport {
            window: 30,
            counting,
            counted_to: counted_to.map(Into::into),
            ..ChurnReport::default()
        };
        let x = ChurnExtras {
            admin: false,
            churn_event: None,
            exit: Some(Vec::new()),
            audiences: Some(Vec::new()),
        };
        let f = Filters::default();
        render(churn(&project(), &Board::default(), &f, &c, &x))
    };
    let said = "These numbers are being counted";
    let since = chrono::DateTime::from_timestamp(1_780_000_000, 0);
    let html = page(Some(Counting { since }), None);
    assert_eq!(html.matches(said).count(), 4, "{html}");
    assert!(html.contains("counted since "), "{html}");
    for none in ["Nothing to compare yet", "Nobody came back"] {
        assert!(!html.contains(none), "{none}: {html}");
    }
    let waits = page(Some(Counting { since: None }), None);
    assert!(waits.contains("being counted.") && !waits.contains("counted since"));
    let there = page(None, Some("2026-12-29"));
    assert!(
        !there.contains(said) && there.contains("up to 2026-12-29"),
        "{there}"
    );
}

/// The chart says to a screen reader what it draws.
#[test]
fn the_churn_chart_is_named_after_what_it_counts() {
    let c = ChurnReport {
        window: 30,
        by_week: vec![("2026-11-02".into(), 3), ("2026-11-09".into(), 5)],
        ..ChurnReport::default()
    };
    let x = ChurnExtras {
        admin: false,
        churn_event: None,
        exit: Some(Vec::new()),
        audiences: Some(Vec::new()),
    };
    let html = render(churn(
        &project(),
        &Board::default(),
        &Filters::default(),
        &c,
        &x,
    ));
    assert!(
        html.contains("aria-label=\"Users churned per week\""),
        "{html}"
    );
    assert!(!html.contains("Daily active people"), "{html}");
}

/// #1147 (D-217): the last places are rows with both shares and a session
/// to watch; none is put forward as the finding.
#[test]
fn churn_lists_the_last_places_without_putting_one_forward() {
    let html = churn_page(vec![
        ("home".into(), 20, 0.3, 0.28),
        ("billing".into(), 12, 0.4, 0.1),
    ]);
    assert!(!html.contains("class=\"card lead\""), "{html}");
    let at = html.find("The last thing they did").unwrap();
    let places = &html[at..];
    assert!(places.contains("40%") && places.contains("10%"), "{places}");
    assert!(places.contains("/p/d/watch?churned_at=billing"), "{places}");
    for word in ["At risk", "Top reasons", "more than usual"] {
        assert!(!html.contains(word), "{word}: {html}");
    }
}

/// Win-back flags that could not be read are not flags nobody came back
/// to, nor no flag.
#[test]
fn win_back_flags_that_cannot_be_read_are_said() {
    let unread = "The win-back flags cannot be read now";
    assert!(churn_with(Vec::new(), None).contains(unread));
    let made = Audience {
        flag: "back".into(),
        enabled: true,
        treated: 10,
        treated_active: 0,
        held: 2,
        held_active: 0,
    };
    let html = churn_with(Vec::new(), Some(vec![made]));
    assert!(!html.contains(unread) && html.contains("flags-edit?key=back"));
    assert!(!churn_page(Vec::new()).contains("in-back flags"));
}

/// With nobody new to follow, how long users stay is not known: it is not
/// "over 90 days" (D-275).
#[test]
fn a_lifetime_nobody_was_followed_for_is_not_known() {
    let page = |arrived, median_days| {
        let c = ChurnReport {
            users: 40,
            arrived,
            median_days,
            ..ChurnReport::default()
        };
        let x = ChurnExtras {
            admin: false,
            churn_event: None,
            exit: Some(Vec::new()),
            audiences: Some(Vec::new()),
        };
        let html = render(churn(
            &project(),
            &Board::default(),
            &Filters::default(),
            &c,
            &x,
        ));
        ["not known", "over 90 days", "12 days"].map(|said| html.contains(said))
    };
    assert_eq!(page(0, None), [true, false, false]);
    assert_eq!(page(9, None), [false, true, false]);
    assert_eq!(page(9, Some(12)), [false, false, true]);
}

/// The reader's limits are said, and a list without one offers neither the
/// export nor the flag.
#[test]
fn quiet_users_are_listed_by_the_readers_limits() {
    let page = |quiet_filter| {
        let c = ChurnReport {
            window: 30,
            quiet: vec![openlens_engine::QuietUser {
                distinct_id: "ana".into(),
                role: None,
                last_day: "2026-12-01".into(),
                idle_days: 9,
                recent_days: 2,
                before_days: 10,
            }],
            quiet_matched: 140,
            quiet_filter,
            ..ChurnReport::default()
        };
        let x = ChurnExtras {
            admin: true,
            churn_event: None,
            exit: Some(Vec::new()),
            audiences: Some(Vec::new()),
        };
        render(churn(
            &project(),
            &Board::default(),
            &Filters::default(),
            &c,
            &x,
        ))
    };
    let all = page(openlens_engine::churn::Quiet::default());
    assert!(all.contains("1 of 140 users"), "{all}");
    assert!(!all.contains("Make the flag"), "{all}");
    let some = page(openlens_engine::churn::Quiet {
        idle_days: Some(8),
        min_drop: None,
    });
    assert!(some.contains("no activity for 8 days or more"), "{some}");
    assert!(some.contains("Make the flag"), "{some}");
    assert!(
        some.contains("/churn/quiet.csv?idle_days=8&amp;min_drop="),
        "{some}"
    );
}

#[test]
fn acquisition_tabs_mark_one_current_tab_each_and_keep_the_filters() {
    let f = Filters {
        role: Some("admin".into()),
        internal: true,
        ..Filters::default()
    };
    let rows = vec![AcquisitionRow {
        value: "search".into(),
        users: 40,
        reached: 10,
        returned: 20,
        judged: 30,
        churned: 6,
        ..AcquisitionRow::default()
    }];
    for (by, last) in [("channel", false), ("campaign", true)] {
        let html = render(acquisition(
            &project(),
            &Board::default(),
            &f,
            &rows,
            by,
            last,
            &FromHome::BeingCounted,
        ));
        let navs: Vec<&str> = html
            .split("<nav class=\"section-tabs\"")
            .skip(1)
            // The section's own tabs, under the top bar, are not the page's.
            .filter(|s| !s.starts_with(" aria-label=\"People\""))
            .map(|s| &s[..s.find("</nav>").unwrap()])
            .collect();
        assert_eq!(navs.len(), 2, "group by, then touch");
        for nav in &navs {
            assert_eq!(nav.matches("aria-current=\"page\"").count(), 1, "{nav}");
            for href in nav.split("href=\"").skip(1) {
                let href = &href[..href.find('"').unwrap()];
                assert!(href.starts_with("/p/d/acquisition?by="), "{href}");
                assert!(
                    href.contains("env=production")
                        && href.contains("role=admin")
                        && href.contains("internal=1"),
                    "{href}"
                );
            }
        }
        let touch = if last { "touch=last" } else { "touch=first" };
        let current = |nav: &str| {
            let a = &nav[..nav.find("aria-current").unwrap()];
            a[a.rfind("href=\"").unwrap()..].to_owned()
        };
        assert!(current(navs[0]).contains(&format!("by={by}")));
        assert!(current(navs[1]).contains(touch));
    }
}

#[test]
fn the_audience_title_is_the_page_title_and_country_names_stay_in_the_map() {
    let a = openlens_engine::Audience {
        countries: vec![("FR".into(), 3), ("DE".into(), 1)],
        devices: vec![("desktop".into(), 3)],
        all_visitors: 4,
        users: 1,
        ..Default::default()
    };
    let html = render(audience(
        &project(),
        &Board::default(),
        &Filters::default(),
        &a,
        true,
        None,
        &FromHome::BeingCounted,
    ));
    let first = html.find("<title>").unwrap();
    let head_title = &html[first..first + html[first..].find("</title>").unwrap()];
    assert!(head_title.contains("Audience"), "{head_title}");
    // The difference with the board's Active users is said (#1168).
    assert!(html.contains("4 visitors with a page view"), "{html}");
    assert!(html.contains("1 of them are users"), "{html}");
    assert!(!head_title.contains("France") && !head_title.contains("Germany"));
    // Every other <title> is a country's, inside the map.
    let map = html.find("<svg class=\"world\"").unwrap();
    let end = map + html[map..].find("</svg>").unwrap();
    let rest: Vec<usize> = html
        .match_indices("<title>")
        .map(|(i, _)| i)
        .filter(|i| *i != first)
        .collect();
    assert!(!rest.is_empty());
    assert!(
        rest.iter().all(|i| (map..end).contains(i)),
        "a <title> outside the map"
    );
}

/// With anonymous users, the counts are averages rounded to whole people, and
/// the shares are made from the days: one visitor in 100 is 1%, and not 1 of
/// the 4 of an average day.
#[test]
fn the_audience_makes_its_shares_from_the_days() {
    let of = |most: i64, one: i64, all: i64| openlens_engine::Audience {
        countries: vec![("FR".into(), most), ("DE".into(), one)],
        devices: vec![("desktop".into(), most), ("phone".into(), one)],
        all_visitors: all,
        users: all,
        ..Default::default()
    };
    let page = |a: &openlens_engine::Audience| {
        let (p, b, f) = (project(), Board::default(), Filters::default());
        render(audience(&p, &b, &f, a, true, None, &FromHome::BeingCounted))
    };
    let mut a = of(4, 1, 4);
    a.days = Some(Box::new(of(99, 1, 100)));
    let html = page(&a);
    assert!(html.contains("4 visitors with a page view"), "{html}");
    assert!(html.contains("then phone, 1.0%"), "{html}");
    assert!(html.contains(">99%<"), "{html}");
    assert!(!html.contains("25%") && !html.contains(">100%<"), "{html}");
    // Without them, the numbers shown are what the shares are made from.
    let html = page(&of(3, 1, 4));
    assert!(html.contains("then phone, 25%"), "{html}");
}

#[test]
fn people_pages_carry_no_style_attribute_and_no_script() {
    let p = project();
    let (b, f) = (Board::default(), Filters::default());
    let rev = openlens_engine::Revenue {
        totals: vec![openlens_engine::Money {
            currency: "EUR".into(),
            total: 120.0,
            orders: 3,
            payers: 2,
            per_active_user: 4.0,
        }],
        by_feature: vec![("checkout".into(), "EUR".into(), 120.0)],
        partial: true,
        ..Default::default()
    };
    let rows = [goal_row(4.0)];
    let pages = [
        render(audience(
            &p,
            &b,
            &f,
            &openlens_engine::Audience::default(),
            false,
            None,
            &FromHome::BeingCounted,
        )),
        render(acquisition(
            &p,
            &b,
            &f,
            &[],
            "channel",
            false,
            &FromHome::BeingCounted,
        )),
        churn_page(vec![("billing".into(), 12, 0.4, 0.1)]),
        render(revenue(&p, &alone(&b), &f, Some(&rev), None)),
        render(goals(
            &p,
            &rows,
            &[],
            &[],
            &[],
            "2027-01-01",
            crate::RowActions {
                me: Some(("u1", true)),
                pending: None,
            },
        )),
    ];
    for html in &pages {
        // The one script allowed: the add dialogs' focus (#1028 B2).
        let rest = crate::palette_script::without_palette(html).replace(crate::dialog_tag(), "");
        assert!(
            !html.contains("style=") && !rest.contains("<script"),
            "{html}"
        );
    }
}

/// The tile of the visitors never linked adds up the averages of the rows,
/// and not their numbers, each rounded up to 1.
#[test]
fn the_visitors_never_linked_are_added_up_before_the_rounding() {
    let row = AcquisitionRow {
        value: "search".into(),
        visitors: 1,
        visitor_days: 5,
        visitors_average: Some(0.5),
        ..AcquisitionRow::default()
    };
    let (p, b, f) = (project(), Board::default(), Filters::default());
    let rows = [row.clone(), row.clone(), row];
    let html = render(acquisition(
        &p,
        &b,
        &f,
        &rows,
        "channel",
        false,
        &FromHome::BeingCounted,
    ));
    let said = "0 signups for 2 visitors never linked";
    assert!(html.contains(said), "{html}");
}

/// The page says that people signed in anonymously are in no column, in an app
/// that has some, even when no visitor came.
#[test]
fn acquisition_says_whom_it_leaves_out() {
    let (p, b, f) = (project(), Board::default(), Filters::default());
    let page = |visitors_average| {
        let row = AcquisitionRow {
            value: "search".into(),
            users: 3,
            visitors_average,
            ..AcquisitionRow::default()
        };
        render(acquisition(
            &p,
            &b,
            &f,
            &[row],
            "channel",
            false,
            &FromHome::BeingCounted,
        ))
    };
    let said = "People signed in anonymously are neither users nor visitors here";
    let html = page(Some(0.0));
    assert!(html.contains(said), "{html}");
    assert!(!page(None).contains(said));
}

/// The rows come by the share that reached value: the top channel is the
/// one with the most users, not the first row.
#[test]
fn the_top_channel_is_the_one_that_brought_the_most_users() {
    let row = |value: &str, users, reached| AcquisitionRow {
        value: value.into(),
        users,
        reached,
        ..AcquisitionRow::default()
    };
    let top = |rows: &[AcquisitionRow]| {
        let html = render(acquisition(
            &project(),
            &Board::default(),
            &Filters::default(),
            rows,
            "channel",
            false,
            &FromHome::BeingCounted,
        ));
        part(&html, "Top channel", "reached value").to_owned()
    };
    let html = top(&[
        row("newsletter", 2, 2),
        row("search", 40, 10),
        row("ads", 40, 5),
    ]);
    // On equal users, the one whose users reached value more often.
    assert!(html.contains("search") && html.contains("25%"), "{html}");
    assert!(html.contains("of its 40 users"), "{html}");
}

/// A board without a block of another page.
fn alone(b: &Board) -> openlens_engine::WithAside {
    openlens_engine::WithAside::of(b.clone(), openlens_engine::Aside::default())
}

/// D-266: amounts counted a while ago say when, and so does their absence:
/// a first payment may have come since.
#[test]
fn revenue_says_when_its_amounts_were_counted() {
    let at = chrono::DateTime::parse_from_rfc3339("2026-12-28T13:05:00Z").unwrap();
    let paid = openlens_engine::Revenue::default();
    let dated = |b: &Board, r| {
        let html = render(revenue(&project(), &alone(b), &Filters::default(), r, None));
        html.contains("Numbers from") && html.contains(">13:05<")
    };
    let mut b = Board::default();
    assert!(!dated(&b, Some(&paid)) && !dated(&b, None));
    b.long_computed_at = Some(at.with_timezone(&chrono::Utc));
    assert!(dated(&b, Some(&paid)) && dated(&b, None));
    // A board kept from before new data: its own hour, for the same reason.
    b.long_computed_at = None;
    b.computed_at = Some(at.with_timezone(&chrono::Utc));
    assert!(dated(&b, Some(&paid)) && dated(&b, None));
}

/// Without payments, Revenue explains which event to send, with the
/// snippet as a code block, in one empty state.
#[test]
fn revenue_without_payments_shows_the_snippet() {
    let html = render(revenue(
        &project(),
        &alone(&Board::default()),
        &Filters::default(),
        None,
        None,
    ));
    assert_eq!(html.matches("class=\"card empty\"").count(), 1);
    let block = &html[html.find("<pre").unwrap_or(0)..];
    assert!(block.starts_with("<pre") && block.contains("<code>openlens.track("));
    assert!(
        !html.contains("style=")
            && !crate::palette_script::without_palette(&html).contains("<script")
    );
}

/// The page of two cohorts and of a falling survival curve, and the cohorts.
fn retention_page() -> (Vec<RetentionRow>, String) {
    let rows = vec![
        RetentionRow {
            week: "2026-10-05".into(),
            users: 41,
            weeks: vec![0.61, 0.5, 0.375],
        },
        RetentionRow {
            week: "2026-10-12".into(),
            users: 29,
            weeks: vec![0.24, 0.2],
        },
    ];
    let stay = Stay {
        window: 14,
        users: 40,
        survival: vec![(0, 1.0), (7, 0.8), (30, 0.45), (60, 0.45), (90, 0.2)],
        median_days: Some(21),
    };
    let html = render(retention(
        &project(),
        &Board::default(),
        &Filters::default(),
        Some(&rows),
        Some(&stay),
        None,
        None,
    ));
    (rows, html)
}

/// #1198: a block that could not be read is said, and the others show.
#[test]
fn a_retention_block_that_cannot_be_read_leaves_the_others() {
    let (rows, stay) = (cohorts(), Stay::default());
    let page = |cohorts, stay| {
        let (b, f) = (Board::default(), Filters::default());
        render(retention(&project(), &b, &f, cohorts, stay, None, None))
    };
    let (table, curve) = ("Weekly cohorts, last 8 weeks", "How long they stay");
    let html = page(None, Some(&stay));
    assert!(html.contains("The weekly cohorts cannot be read now"));
    assert!(html.contains(curve) && !html.contains(table), "{html}");
    let html = page(Some(&rows[..]), None);
    assert!(html.contains("How long people stay cannot be read now"));
    assert!(html.contains(table) && !html.contains(curve), "{html}");
}

/// #1098: the page says the rhythm, or that it is not known and why, and
/// marks a feature used at another rhythm than the map expects.
#[test]
fn the_retention_tab_says_the_rhythm_or_why_it_is_not_known() {
    use openlens_engine::rhythm::{ChurnInForce, FeatureRhythm, Interval, Rhythm, Windows};
    let page = |app: Interval| {
        let r = Rhythm {
            environment: "production".into(),
            days: 90,
            windows: Windows::of(&app, None),
            churn_in_force: ChurnInForce {
                days: 14,
                set: false,
            },
            features: vec![FeatureRhythm {
                key: "report".into(),
                name: Some("Report".into()),
                declared: Some("daily".into()),
                differs: app.rhythm.map(|_| true),
                interval: app.clone(),
            }],
            unavailable_days: vec!["2026-11-02".into(), "2026-11-03".into()],
            uncounted_days: vec!["2026-11-02".into()],
            note: app.why.clone().unwrap_or_else(|| "The note.".into()),
            app,
        };
        let stay = Stay::default();
        let f = Filters::default();
        render(retention(
            &project(),
            &Board::default(),
            &f,
            Some(&[]),
            Some(&stay),
            Some(&r),
            None,
        ))
    };
    let known = page(Interval::new(20, 12, 7.0, 6.0, 8.0));
    assert!(
        known.contains("<strong>Weekly</strong>") && known.contains(">differs<"),
        "{known}"
    );
    assert!(
        known.contains("2 older days are not counted per feature")
            && known.contains("1 older day is not counted at all"),
        "{known}"
    );
    let unknown = page(Interval::new(4, 2, 7.0, 6.0, 8.0));
    assert!(unknown.contains("<strong>Not known</strong>") && unknown.contains("Not enough data"));
    assert!(!unknown.contains(">differs<"));
}

/// #1105: the page shows who came and left, and says so when a part
/// could not be read.
#[test]
fn the_retention_tab_shows_who_came_and_who_left() {
    use openlens_engine::use_shape::{Growth, Shape};
    let mut s = Shape {
        environment: "production".into(),
        feature: None,
        account: None,
        period_days: 7,
        period_from: "rhythm",
        people: 9,
        active_days: vec![5, 1, 0, 0, 3, 0, 0],
        growth: vec![Growth {
            from: "2026-12-01".into(),
            to: "2026-12-07".into(),
            active: 9,
            before: 11,
            new: 2,
            back: 1,
            stayed: 6,
            left: 5,
            change: -2,
            quick_ratio: Some(0.6),
        }],
        accounts: None,
        roles: Vec::new(),
        features: Vec::new(),
        sentences: vec!["More people left than came.".into()],
        unavailable_days: Vec::new(),
        uncounted_days: Vec::new(),
        notes: Vec::new(),
    };
    let (stay, f) = (Stay::default(), Filters::default());
    let b = Board::default();
    let page = |s: &Shape| {
        render(retention(
            &project(),
            &b,
            &f,
            Some(&[]),
            Some(&stay),
            None,
            Some(s),
        ))
    };
    let html = page(&s);
    assert!(html.contains("More people left than came.") && html.contains("(-2)"));
    assert!(html.contains("2026-12-01 to 2026-12-07"));
    assert!(!html.contains(" style="));
    s.growth.clear();
    assert!(page(&s).contains("Nobody was active yet"));
}

#[test]
fn the_retention_tab_shows_the_cohort_numbers_the_board_had() {
    let (rows, html) = retention_page();
    // The same table, from the same rows, as the board drew it. The body
    // is compared: the column tooltip's id is numbered per render.
    let alone = cohort_table(&rows, "UTC").into_string();
    let body = &alone[alone.find("<tbody>").unwrap()..alone.find("</tbody>").unwrap()];
    assert!(html.contains(body));
    let table = &html[html.find("<table class=\"heat\"").unwrap()..];
    let table = &table[..table.find("</table>").unwrap()];
    for r in &rows {
        let row = &table[table.find(&r.week).unwrap()..];
        let row = &row[..row.find("</tr>").unwrap()];
        for share in &r.weeks {
            assert!(row.contains(&pct(*share)), "{row}");
        }
    }
    assert!(!html.contains(" style="));
}

/// Three weekly cohorts; the newest is still living its week 1.
fn cohorts() -> Vec<RetentionRow> {
    vec![
        RetentionRow {
            week: "2026-10-05".into(),
            users: 41,
            weeks: vec![0.61, 0.5],
        },
        RetentionRow {
            week: "2026-10-12".into(),
            users: 29,
            weeks: vec![0.24, 0.2],
        },
        RetentionRow {
            week: "2026-10-19".into(),
            users: 12,
            weeks: vec![0.93],
        },
    ]
}

#[test]
fn heat_cells_are_shaded_by_tenths() {
    use crate::board::tenth;
    assert!(tenth(1.0) > tenth(0.5));
    assert!(tenth(0.5) > tenth(0.04));
    let html = cohort_table(&cohorts(), "UTC").into_string();
    let heat = part(&html, r#"<table class="heat">"#, "</table>");
    assert!(heat.contains(r#"class="hc p9">93%"#), "{heat}");
    assert!(heat.contains(r#"class="hc p5">50%"#), "{heat}");
}

/// The line over the cohorts (#619), on the board until #1198: the two
/// complete cohorts the engine picked and its tag, not the newest one's
/// week still running.
#[test]
fn the_retention_line_names_two_complete_cohorts_and_which_way_it_went() {
    let rows = cohorts();
    let t = openlens_engine::retention_trend(&rows).unwrap();
    let html = cohort_table(&rows, "UTC").into_string();
    let line = part(&html, r#"id="coh-h""#, "<table");
    assert!(
        line.contains(&pct(t.oldest.1)) && line.contains(&pct(t.newest.1)),
        "{line}"
    );
    let partial = rows.last().unwrap().weeks[0];
    assert!(!line.contains(&pct(partial)), "{line}");
    let tag = if t.newest.1 < t.oldest.1 {
        "Falling"
    } else {
        "Rising"
    };
    assert!(line.contains(tag), "{line}");
    // Two cohorts: the line names both, no bars.
    assert!(!line.contains("spark cohorts"), "{line}");
    // Too few complete cohorts: the line says why, without numbers.
    let html = cohort_table(&rows[2..], "UTC").into_string();
    let line = part(&html, r#"id="coh-h""#, "<table");
    assert!(
        line.contains("Not enough complete cohorts") && !line.contains('%'),
        "{line}"
    );
}

#[test]
fn the_retention_line_draws_every_complete_cohort_once_there_are_three() {
    let row = |week: &str, w1: f64| RetentionRow {
        week: week.into(),
        users: 20,
        weeks: vec![w1, 0.1],
    };
    let mut rows = vec![
        row("2026-10-05", 0.6),
        row("2026-10-12", 0.5),
        row("2026-10-19", 0.4),
        row("2026-10-26", 0.3),
    ];
    // The newest cohort is still in its week 1: not drawn.
    rows.push(RetentionRow {
        week: "2026-11-02".into(),
        users: 9,
        weeks: vec![0.9],
    });
    let html = cohort_table(&rows, "UTC").into_string();
    let bars = part(&html, r#"<svg class="spark cohorts""#, "</svg>");
    assert_eq!(bars.matches("<rect").count(), 4, "{bars}");
    assert!(!bars.contains(&pct(0.9)), "{bars}");
}

#[test]
fn the_survival_curve_steps_down_as_users_leave_and_says_its_points() {
    let (_, html) = retention_page();
    let svg = &html[html.find("<svg class=\"survival\"").unwrap()..];
    let svg = &svg[..svg.find("</svg>").unwrap()];
    // A step line: horizontal then vertical moves only.
    let path = svg.split("class=\"km\" d=\"").nth(1).unwrap();
    let path = &path[..path.find('"').unwrap()];
    assert!(path.starts_with('M') && path.contains(" H") && path.contains(" V"));
    assert!(!path.contains('L') && !path.contains('C'), "{path}");
    // Lower share, lower on the chart (larger y); equal shares, same y.
    let ys: Vec<f64> = svg
        .split(" cy=\"")
        .skip(1)
        .map(|s| s[..s.find('"').unwrap()].parse().unwrap())
        .collect();
    assert_eq!(ys.len(), 5);
    assert!(ys.windows(2).all(|w| w[0] <= w[1]), "{ys:?}");
    assert_eq!(ys[2], ys[3]);
    assert!(ys[0] < ys[4]);
    // The text alternative lists every point.
    let desc = &svg[svg.find("<desc").unwrap()..svg.find("</desc>").unwrap()];
    for (d, s) in [(0, 1.0), (7, 0.8), (30, 0.45), (60, 0.45), (90, 0.2)] {
        assert!(desc.contains(&format!("day {d}: {}", pct(s))), "{desc}");
    }
    assert!(svg.contains("role=\"img\"") && svg.contains("aria-labelledby="));
}

#[test]
fn churn_no_longer_lists_how_long_they_stay() {
    // The curve is on Retention: Churn links there instead of repeating it.
    let html = churn_page(Vec::new());
    assert!(!html.contains("How long they stay"));
    assert!(html.contains("/p/d/retention"));
}

/// "Watch one" looks where the page looks: it left the filters out, so a
/// staging page opened a session of production, or found none.
#[test]
fn a_session_to_watch_keeps_the_filters_of_the_page() {
    let c = ChurnReport {
        last_place: vec![("billing".into(), 12, 0.4, 0.1)],
        ..ChurnReport::default()
    };
    let x = ChurnExtras {
        admin: false,
        churn_event: None,
        exit: Default::default(),
        audiences: Some(Vec::new()),
    };
    let f = Filters {
        environment: "staging".into(),
        role: Some("owner".into()),
        ..Filters::default()
    };
    let html = render(churn(&project(), &Board::default(), &f, &c, &x));
    let link = "/p/d/watch?churned_at=billing&amp;env=staging&amp;role=owner\"";
    assert!(html.contains(link), "{html}");
}
