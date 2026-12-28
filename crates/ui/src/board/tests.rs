//! The Focus board's tests (#543 adds the v2 ones at the end).

use super::*;
use openlens_engine::{
    BoardWindow, Insight, Period, ReleaseRow, RetentionRow, Sessions, TaskValue,
};

#[test]
fn the_waiting_panel_says_the_wait_and_hides_when_the_board_follows() {
    let p = ProjectInfo {
        id: "p1",
        name: "P",
        key: "k",
    };
    let known = board_shell(&p, Some(4)).into_string();
    assert!(known.contains("Computing the board…"), "{known}");
    assert!(known.contains("about 4 s"), "{known}");
    assert!(
        known.contains(r#"class="board-waiting" role="status" aria-live="polite""#),
        "{known}"
    );
    let unknown = board_shell(&p, None).into_string();
    assert!(unknown.contains("a few seconds"), "{unknown}");
    // The panel is the last thing in `<main>`: the board streamed after
    // it makes it no longer the last child, which hides it.
    let cut = known.rfind("</main>").unwrap();
    assert!(known[..cut].trim_end().ends_with("</div></div>"), "{known}");
    assert!(crate::CSS.contains(".board-waiting:not(:last-child) { display: none; }"));
    assert!(crate::CSS.contains(
        "@media (prefers-reduced-motion: reduce) { .board-waiting .spinner, .board-waiting .waiting-bar span { animation: none; } }"
    ));
}

#[test]
fn the_period_picker_keeps_the_window_and_the_filters() {
    let b = Board {
        window: Some(BoardWindow {
            releases: vec!["v2".into(), "v1".into()],
            ..BoardWindow::default()
        }),
        ..Board::default()
    };
    let day = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
    let f = Filters {
        role: Some("admin".into()),
        window: openlens_engine::Window::Range {
            from: day("2026-10-01"),
            to: day("2026-10-31"),
        },
        ..Filters::default()
    };
    let bar = context_bar("p1", &b, &f, "", true).into_string();
    let html = crate::components::tests::pop_form(&bar, "Period");
    assert!(html.contains(r#"method="get""#), "{html}");
    assert!(html.contains(r#"name="from" value="2026-10-01""#), "{html}");
    assert!(html.contains(r#"name="to" value="2026-10-31""#), "{html}");
    assert!(html.contains(r#"name="role" value="admin""#), "{html}");
    assert!(
        html.contains(r#"<input type="radio" name="since" value="v1">Since v1"#),
        "{html}"
    );
    assert!(!bar.contains("<script"), "no JavaScript");
    // Both date fields point at the format hint (#557), which exists.
    assert_eq!(
        bar.matches(r#"type="date""#).count(),
        bar.matches(r#"aria-describedby="period-date-format""#)
            .count(),
        "{bar}"
    );
    assert!(
        html.contains(r#"id="period-date-format">Dates as YYYY-MM-DD<"#),
        "{html}"
    );
    // A past release is checked, and the dates are left empty.
    let f = Filters {
        window: openlens_engine::Window::Since {
            release: "v1".into(),
        },
        ..Filters::default()
    };
    let bar = context_bar("p1", &b, &f, "", true).into_string();
    let html = crate::components::tests::pop_form(&bar, "Period");
    assert!(html.contains(r#"value="v1" checked"#), "{html}");
    assert!(!html.contains(r#"name="from" value"#), "{html}");
    // The other chips carry the window along.
    let env = crate::components::tests::pop_form(&bar, "Environment");
    assert!(env.contains(r#"name="since" value="v1""#), "{env}");
}

#[test]
fn the_board_names_the_window_it_reads() {
    let mut b = Board::default();
    assert_eq!(period(&b, "last 7 days"), "last 7 days", "fixed windows");
    b.window = Some(BoardWindow {
        release: Some("v2.1".into()),
        days: 4,
        label: "Since v2.1 (4 days)".into(),
        current: Period {
            users: 12,
            ..Period::default()
        },
        previous: Period {
            users: 10,
            ..Period::default()
        },
        ..BoardWindow::default()
    });
    assert_eq!(period(&b, "last 7 days"), "since v2.1 (4 days)");
    // One line under the title (#588).
    let head = subtitle("p1", &b, &Filters::default(), "everyone").into_string();
    assert!(head.contains("Since v2.1 (4 days)"), "{head}");
    assert!(head.contains("compared with the 4 days before."), "{head}");
    // One release read: no count of the releases in it.
    assert!(!head.contains("in this period"), "{head}");
    // The Trends card names its two lines in whole days (#1059).
    b.curves = Some(curves(4));
    let card = charts::trends("p1", &b, &[]).into_string();
    let legend = between(&card, r#"class="legend""#, "</p>");
    assert!(
        legend.contains("Last 4 days") && legend.contains("The 4 days before"),
        "{legend}"
    );
}

/// The default window (D-161): the last 7 days, how many releases went
/// out in them with a link to the Releases page, and a marker per release
/// on the day it was first seen.
#[test]
fn the_last_7_days_count_and_mark_their_releases() {
    let marker = |r: &str, at: &str| openlens_engine::ReleaseMarker {
        release: r.into(),
        first_seen: at.into(),
    };
    let mut b = Board {
        dau_series: vec![
            ("2026-11-16".into(), 8),
            ("2026-11-17".into(), 80),
            ("2026-11-18".into(), 40),
        ],
        ..Board::default()
    };
    b.window = Some(BoardWindow {
        days: 7,
        label: "Last 7 days".into(),
        releases_in_window: vec![
            marker("2026-11-17.1", "2026-11-17 09:12"),
            marker("2026-11-17.2", "2026-11-17 15:40"),
            marker("2026-11-18.1", "2026-11-18 08:05"),
        ],
        ..BoardWindow::default()
    });
    let head = subtitle("p1", &b, &Filters::default(), "everyone").into_string();
    assert!(head.contains("Last 7 days"), "{head}");
    assert!(head.contains("compared with the 7 days before."), "{head}");
    assert!(
        head.contains(r#"href="/p/p1/releases?env=production">3 releases in this period."#),
        "{head}"
    );
    // One marker per day with a release on the Trends chart, naming them
    // all; none on a day without one.
    b.curves = Some(curves(3));
    let card = charts::trends("p1", &b, &[]).into_string();
    let chart = between(&card, r#"<svg class="tchart""#, "</svg>");
    assert_eq!(chart.matches(r#"<g class="rel">"#).count(), 2, "{chart}");
    let on_17 = between(chart, "<title>17 Nov", "</title>");
    assert!(
        on_17.contains("2026-11-17.1") && on_17.contains("2026-11-17.2"),
        "{chart}"
    );
    assert!(!chart.contains("<title>16 Nov"), "{chart}");
    // The tiles' curves mark the same days.
    let tiles = tiles::outcomes("p1", &Filters::default(), &b, None).into_string();
    let curve = between(&tiles, r#"<svg class="spl""#, "</svg>");
    assert!(curve.contains(r#"<line class="rel""#), "{tiles}");
    // Without a release in the window, the line says so.
    b.window = Some(BoardWindow {
        days: 7,
        label: "Last 7 days".into(),
        ..BoardWindow::default()
    });
    let head = subtitle("p1", &b, &Filters::default(), "everyone").into_string();
    assert!(head.contains("No release in this period."), "{head}");
}

#[test]
fn the_page_head_says_the_window_once() {
    let html = page(&full());
    let head = between(
        &html,
        r#"<div class="page-head">"#,
        r#"<div class="actions">"#,
    );
    assert_eq!(head.matches("<p").count(), 1, "one subtitle: {head}");
    assert!(head.contains("compared with the 10 days before."), "{head}");
    // The window's users are the Active users tile, against the days
    // before.
    let tiles = between(&html, r#"id="out-h""#, "</section>");
    let au = between(tiles, "Active users", r#"<div class="kpi-slot">"#);
    assert!(au.contains(">144<"), "{au}");
    assert!(au.contains("vs the 10 days before"), "{au}");
}

#[test]
fn the_board_reads_in_the_mockup_order() {
    let mut b = full();
    b.role_gaps = vec![("Admin ".into(), 3)];
    let html = page(&b);
    let at = |needle: &str| {
        html.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing: {html}"))
    };
    // The v3 mockup (#1059): focus, what people use most, is the product
    // getting better, the trends beside in flight, then the people.
    let order = [
        r#"class="card lead""#,
        r#"class="card ranked""#,
        r#"id="use-h""#,
        r#"id="out-h""#,
        r#"id="trend-h""#,
        r#"id="loop-h""#,
        "Do they come back?",
    ];
    for w in order.windows(2) {
        assert!(at(w[0]) < at(w[1]), "{} before {}", w[0], w[1]);
    }
    // The retention line ends the board (#620): the release comparison
    // and the secondary cards left for their pages, no disclosure stays.
    let tail = &html[at("Do they come back?")..];
    assert!(
        !tail.contains("<section") && !tail.contains("<details"),
        "{tail}"
    );
    assert!(!html.contains(r#"class="card disclose"#), "{html}");
}

#[test]
fn ranked_insights_carry_no_next_step() {
    let b = full();
    let html = page(&b);
    let ranked = between(&html, r#"class="card ranked""#, "</ol>");
    assert!(!ranked.contains("Next step"), "{ranked}");
    assert!(!ranked.contains(&b.insights[1].next_step), "{ranked}");
    let lead = between(&html, r#"class="card lead""#, r#"class="card ranked""#);
    assert!(lead.contains("Next step") && lead.contains(&b.insights[0].next_step));
}

#[test]
fn the_release_table_prints_first_seen_as_the_other_screens_do() {
    // #556: the table printed the engine's ISO string (`…T20:49`). Since
    // #620 the table is on the Releases page; the board prints no first
    // seen at all, in either form, and no ISO time anywhere.
    let p = ProjectInfo {
        id: "p1",
        name: "P",
        key: "k",
    };
    let b = Board {
        total_events: 1,
        releases: vec![openlens_engine::ReleaseRow {
            release: "v2".into(),
            first_seen: "2026-11-16T20:49:31.5Z".into(),
            users: 3,
            sessions: 4,
            ..openlens_engine::ReleaseRow::default()
        }],
        ..Board::default()
    };
    let html = board(&p, &b, &Filters::default(), "h", &[], None, &[]).into_string();
    assert!(
        !html.contains("2026-11-16 20:49") && !html.contains("First seen"),
        "{html}"
    );
    assert!(!crate::tests::has_iso_time(&html), "{html}");
}

pub(super) fn project() -> ProjectInfo<'static> {
    ProjectInfo {
        id: "p1",
        name: "P",
        key: "k",
    }
}

pub(super) fn insight(kind: &'static str, subject: &str) -> Insight {
    Insight {
        kind,
        title: format!("{kind} title"),
        evidence: format!("{kind} evidence"),
        next_step: format!("{kind} next step"),
        score: 1.0,
        subject: subject.into(),
        figure: None,
        app_outcomes: Vec::new(),
        sessions: Vec::new(),
    }
}

/// A board with three insights, a window compared with the one before,
/// a few days of active users, two releases and three cohorts.
pub(super) fn full() -> Board {
    let now = Sessions {
        count: 600,
        avg_secs: 200.0,
        bounce_rate: 0.1,
        error_rate: 0.33,
        tasks_per_user_day: 2.0,
        tasks_per_session: 2.48,
        value: TaskValue::new(600, 450, true),
        ..Sessions::default()
    };
    Board {
        total_events: 100,
        insights: vec![
            insight("release_regression", "v2"),
            insight("churn_point", "billing"),
            insight("role_blind_spot", "admin:reports"),
        ],
        sessions: now.clone(),
        window: Some(BoardWindow {
            release: Some("v2".into()),
            days: 10,
            label: "Since v2 (10 days)".into(),
            current: Period {
                users: 144,
                sessions: now,
            },
            previous: Period {
                users: 150,
                sessions: Sessions {
                    count: 700,
                    avg_secs: 250.0,
                    bounce_rate: 0.1,
                    error_rate: 0.03,
                    tasks_per_user_day: 2.0,
                    tasks_per_session: 2.6,
                    value: TaskValue::new(700, 560, true),
                    ..Sessions::default()
                },
            },
            ..BoardWindow::default()
        }),
        dau_series: vec![
            ("2026-11-16".into(), 8),
            ("2026-11-17".into(), 80),
            ("2026-11-18".into(), 40),
        ],
        releases: vec![
            ReleaseRow {
                release: "v2".into(),
                first_seen: "2026-11-16T20:49:31Z".into(),
                users: 144,
                all_visitors: 200,
                sessions: 623,
                error_rate: 0.334,
                avg_secs: 237.0,
                bounce_rate: 0.0,
                tasks_per_session: 2.48,
                value: TaskValue::new(623, 467, true),
                ..ReleaseRow::default()
            },
            ReleaseRow {
                release: "v1".into(),
                first_seen: "2026-09-03T10:00:00Z".into(),
                users: 300,
                all_visitors: 420,
                sessions: 4814,
                error_rate: 0.029,
                avg_secs: 272.0,
                bounce_rate: 0.032,
                tasks_per_session: 2.76,
                value: TaskValue::new(4814, 3851, true),
                ..ReleaseRow::default()
            },
        ],
        retention_trend: openlens_engine::retention_trend(&cohorts()),
        retention: cohorts(),
        curves: Some(curves(10)),
        ..Board::default()
    }
}

/// Curves over `2 × days` days ending on 2026-11-18: more users each day,
/// a tenth of the sessions with an error, no page load measured.
pub(super) fn curves(days: usize) -> openlens_engine::Curves {
    let last = chrono::NaiveDate::from_ymd_opt(2026, 11, 18).unwrap();
    let series = (0..2 * days)
        .map(|i| openlens_engine::CurveDay {
            day: (last - chrono::Duration::days((2 * days - 1 - i) as i64)).to_string(),
            users: 10 + i as i64,
            sessions: 20,
            errored: 2,
            value: TaskValue::new(20, 15, true),
            lcp_p75: None,
            mood: [0; 3],
        })
        .collect();
    openlens_engine::Curves {
        days,
        series,
        features: Vec::new(),
    }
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

pub(super) fn page(b: &Board) -> String {
    board(&project(), b, &Filters::default(), "h", &[], None, &[]).into_string()
}

fn shared_page(b: &Board) -> String {
    render_shared(|| board(&project(), b, &Filters::default(), "h", &[], None, &[])).into_string()
}

/// The part of `html` from `from` to the next `to` after it.
pub(super) fn between<'a>(html: &'a str, from: &str, to: &str) -> &'a str {
    let start = html.find(from).unwrap();
    let end = html[start..].find(to).map_or(html.len(), |e| start + e);
    &html[start..end]
}

#[test]
fn the_first_insight_leads_and_the_others_are_ranked() {
    let b = full();
    let html = page(&b);
    assert_eq!(html.matches(r#"class="card lead""#).count(), 1, "{html}");
    assert_eq!(
        html.matches(r#"<li class="row">"#).count(),
        b.insights.len() - 1,
        "{html}"
    );
    assert!(html.contains(&format!(
        r#"<span class="count">{}</span>"#,
        b.insights.len()
    )));
    let lead = between(&html, r#"class="card lead""#, r#"class="card ranked""#);
    assert!(lead.contains(&b.insights[0].title), "{lead}");
    assert_eq!(lead.matches("btn primary").count(), 1, "one primary action");
    assert!(
        !lead.contains("Create ticket") && !lead.contains("/tickets/new"),
        "OpenLens creates no ticket (D-166): {lead}"
    );
    // The release table holds both error rates: the lead compares them.
    assert!(lead.contains(r#"<dl class="compare">"#), "{lead}");
    assert!(lead.contains("4,814 sessions"), "{lead}");
    // A churn insight carries no two comparable values: no comparison.
    let mut churn = full();
    churn.insights.remove(0);
    let html = page(&churn);
    let lead = between(&html, r#"class="card lead""#, r#"class="card ranked""#);
    assert!(lead.contains(&churn.insights[0].title), "{lead}");
    assert!(!lead.contains("compare"), "{lead}");
    assert_eq!(
        html.matches(r#"<li class="row">"#).count(),
        churn.insights.len() - 1
    );
}

#[test]
fn every_kpi_delta_has_a_sign_and_says_what_it_compares_with() {
    let html = page(&full());
    let tiles = between(&html, r#"id="out-h""#, "</section>");
    let deltas: Vec<&str> = tiles
        .split(r#"<span class="delta "#)
        .skip(1)
        .map(|s| s.split("</div>").next().unwrap())
        .collect();
    assert_eq!(deltas.len(), 3, "reach, value, quality: {tiles}");
    for d in &deltas {
        assert!(
            d.contains("#i-up") || d.contains("#i-down") || d.contains("#i-right"),
            "an icon: {d}"
        );
        assert!(d.contains('+') || d.contains('−'), "a sign: {d}");
        assert!(
            d.contains("vs the 10 days before") || d.contains("was ") || d.contains("v1: "),
            "what it is compared with: {d}"
        );
    }
    // Errors went up: that tile alerts, says it in words, and only it.
    assert_eq!(tiles.matches("is-alert").count(), 1);
    let alert = between(tiles, "is-alert", "</a>");
    assert!(alert.contains("Sessions with errors"), "{alert}");
    assert!(
        alert.contains("(worse)") && alert.contains("was 3.0%"),
        "{alert}"
    );
    // Without a window compared with the one before, no delta at all.
    let mut fixed = full();
    fixed.window = None;
    let html = page(&fixed);
    let tiles = between(&html, r#"id="out-h""#, "</section>");
    assert!(!tiles.contains(r#"class="delta "#) && !tiles.contains("is-alert"));
}

#[test]
fn each_kpi_definition_opens_from_its_button() {
    let html = page(&full());
    let tiles = between(&html, r#"id="out-h""#, "</section>");
    let targets: Vec<&str> = tiles
        .split("popovertarget=\"")
        .skip(1)
        .map(|s| s.split('"').next().unwrap())
        .collect();
    assert_eq!(targets.len(), 5, "one per tile: {tiles}");
    for t in targets {
        assert!(
            tiles.contains(&format!(r#"popover="auto" id="{t}""#)),
            "{t} has its popover"
        );
        // Placed by its own button (the CSP forbids style=).
        assert!(crate::CSS.contains(&format!("#{t}-btn {{ anchor-name: --{t}; }}")));
        assert!(crate::CSS.contains(&format!("#{t} {{ position-anchor: --{t}; }}")));
    }
    assert!(tiles.contains(r#"aria-label="Definition: Sessions with errors""#));
}

#[test]
fn heat_cells_are_shaded_by_tenths() {
    assert!(charts::tenth(1.0) > charts::tenth(0.5));
    assert!(charts::tenth(0.5) > charts::tenth(0.04));
    // The cohort table lives on People › Retention since #619.
    let html = crate::people::cohort_table(&full()).into_string();
    let heat = between(&html, r#"<table class="heat">"#, "</table>");
    assert!(heat.contains(r#"class="hc p9">93.0%"#), "{heat}");
    assert!(heat.contains(r#"class="hc p5">50.0%"#), "{heat}");
}

#[test]
fn the_board_has_no_inline_style_or_script() {
    for html in [page(&full()), shared_page(&full())] {
        assert!(!html.contains(" style="), "{html}");
        // Only the first-party enhancements: the Ctrl K palette (#1028 B3),
        // the filters and the toasts (B4), D-136.
        let rest = crate::palette_script::without_palette(&html);
        assert!(!rest.contains("<script"), "{html}");
    }
}

#[test]
fn the_shared_board_hides_what_needs_a_login() {
    let b = full();
    // A release marker on the chart: its Timeline link (the release table
    // that also linked there left the board, #620).
    let marks = [Mark {
        day: "2026-11-16".into(),
        kind: "release".into(),
        text: "v2 first seen".into(),
        id: None,
        by: None,
        author_id: None,
    }];
    let render = || board(&project(), &b, &Filters::default(), "h", &[], None, &marks);
    let own = render().into_string();
    let shared = render_shared(render).into_string();
    assert!(
        shared.contains(&b.insights[0].title) && shared.contains("Is the product getting better?")
    );
    for needle in [
        "/digest",
        "/watch?",
        r#"<a class="card kpi"#,
        "/errors?",
        "/timeline",
    ] {
        assert!(own.contains(needle), "the signed-in board has {needle}");
        assert!(!shared.contains(needle), "the shared board hides {needle}");
    }
}

#[test]
fn the_board_keeps_one_retention_line_and_the_table_moves() {
    let b = full();
    let t = b.retention_trend.clone().unwrap();
    let html = page(&b);
    let line = between(&html, r#"id="ret-h""#, "</section>");
    // The two complete cohorts' numbers, as the engine picked them, and
    // its tag; not the newest cohort's partial week.
    assert!(
        line.contains(&pct(t.oldest.1)) && line.contains(&pct(t.newest.1)),
        "{line}"
    );
    let partial = cohorts().last().unwrap().weeks[0];
    assert!(!line.contains(&pct(partial)), "{line}");
    let tag = if t.newest.1 < t.oldest.1 {
        "Falling"
    } else {
        "Rising"
    };
    assert!(line.contains(tag), "{line}");
    assert!(line.contains("/p/p1/retention"), "{line}");
    // The table is on the Retention tab, not here.
    assert!(!html.contains("First seen (week of)"), "{html}");
    // Too few complete cohorts: the line says why, without numbers.
    let early = Board {
        retention_trend: None,
        ..full()
    };
    let html = page(&early);
    let line = between(&html, r#"id="ret-h""#, "</section>");
    assert!(
        line.contains("Not enough complete cohorts") && !line.contains('%'),
        "{line}"
    );
}

/// One release's numbers: `bad` of `sessions` sessions hit an error.
pub(super) fn side(
    release: &str,
    users: i64,
    sessions: i64,
    bad: i64,
) -> openlens_engine::verdict::Side {
    openlens_engine::verdict::Side {
        release: release.into(),
        users,
        sessions,
        bounced: sessions / 4,
        error_sessions: bad,
        ended_sessions: sessions,
        task_sessions: sessions / 2,
        tasks: sessions,
        avg_secs: 60.0,
        ..openlens_engine::verdict::Side::default()
    }
}

/// v2 compared with v1 by the engine: `bad` of its 400 sessions hit an
/// error (v1: 10 of 500).
pub(super) fn compared(bad: i64) -> openlens_engine::board_verdict::LatestRelease {
    let r = openlens_engine::verdict::compare(
        openlens_engine::audience::Audience::Normal,
        "production",
        &side("v2", 120, 400, bad),
        Some(&side("v1", 150, 500, 10)),
        30,
        &[],
    );
    openlens_engine::board_verdict::LatestRelease::Compared(Box::new(r))
}

/// [`compared`], with a finding on v2.
pub(super) fn found(bad: i64, conclusion: &str) -> openlens_engine::board_verdict::LatestRelease {
    let mut l = compared(bad);
    if let openlens_engine::board_verdict::LatestRelease::Compared(r) = &mut l {
        r.set_finding(Some(crate::release_verdict::finding(
            "v2",
            conclusion,
            "One session in five hits <an> error.",
        )));
    }
    l
}

fn status(state: &'static str, open: &[&str]) -> openlens_engine::commands::alerts::Status {
    openlens_engine::commands::alerts::Status {
        state,
        since: (!open.is_empty()).then_some(1_700_000_000),
        open: open
            .iter()
            .map(|r| ((*r).to_owned(), 1_700_000_000, "cause".to_owned()))
            .collect(),
        maintenance: Vec::new(),
        failing_channels: Vec::new(),
        last_event: None,
        stopped_alerts: 0,
    }
}

/// A silent app is up while its probe answers (#1143): the last event is a
/// figure next to the state.
#[test]
fn a_silent_app_reads_up_with_the_time_of_its_last_event() {
    let b = Board {
        alerts: Some(openlens_engine::commands::alerts::Status {
            last_event: Some(1_700_000_000),
            stopped_alerts: 7,
            ..status("up", &[])
        }),
        ..full()
    };
    let html = page(&b);
    let app = cells(&html).remove(0);
    assert!(app.starts_with("good") && app.contains(">Up<"), "{app}");
    assert!(app.contains("no event since 2023-11-14"), "{app}");
    // The alerts an upgrade stopped are named until they are reviewed,
    // never on a shared board.
    let notice = "7 alerts stopped with the upgrade";
    assert!(html.contains(notice) && html.contains("/p/p1/rules?drafts=1#drafts"));
    assert!(!shared_page(&b).contains(notice));
    assert!(!page(&full()).contains("stopped with the upgrade"));
}

/// The strip's cells, as rendered.
fn cells(html: &str) -> Vec<String> {
    let strip = between(html, r#"aria-label="Production right now""#, "</section>");
    strip
        .split(r#"class="tone-"#)
        .skip(1)
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_failing_alert_channel_is_flagged_but_never_on_a_share() {
    let b = Board {
        alerts: Some(openlens_engine::commands::alerts::Status {
            failing_channels: vec!["#ops Slack".into()],
            ..status("up", &[])
        }),
        ..full()
    };
    let html = page(&b);
    let flagged = cells(&html)
        .into_iter()
        .find(|c| c.contains("Alerts failing"));
    assert!(flagged.is_some_and(|c| !c.starts_with("good") && c.contains("#ops Slack")));
    assert!(!shared_page(&b).contains("#ops Slack"));
}

/// Once the required setup steps are done, the setup is a chip in the
/// page header, every step counted, linking to the checklist; while one
/// is left, the strip's Setup cell says so and there is no chip (#1028 B6).
#[test]
fn the_setup_folds_into_a_header_chip_once_its_required_steps_are_done() {
    let done = Board {
        setup: Some((3, 3)),
        setup_steps: Some((4, 6)),
        ..full()
    };
    let html = page(&done);
    let chip = html.find("Setup 4 of 6").unwrap();
    assert!(html.find("Focus board</h1>").unwrap() < chip);
    assert!(chip < html.find(r#"class="card lead""#).unwrap());
    let link = &html[html[..chip].rfind("<a ").unwrap()..chip];
    assert!(link.contains(r#"href="/p/p1/setup""#), "{link}");
    // A shared board never shows it.
    assert!(!shared_page(&done).contains("Setup 4 of 6"));
    let left = Board {
        setup: Some((1, 3)),
        setup_steps: Some((2, 6)),
        ..full()
    };
    assert!(!page(&left).contains("Setup 2 of 6"));
}

#[test]
fn the_status_strip_says_each_state_in_a_word_and_drops_setup_once_done() {
    let fine = Board {
        alerts: Some(status("up", &[])),
        latest_release: Some(found(8, "healthy")),
        setup: Some((3, 3)),
        map_version: Some(1),
        ..full()
    };
    let html = page(&fine);
    // Before what to focus on, after the page head.
    assert!(html.find(r#"class="card now""#) < html.find(r#"class="card lead""#));
    let all = cells(&html);
    // Setup done and every role mapped: no Setup cell, it would say the
    // same every day.
    assert_eq!(all.len(), 3, "App, Latest release, Incidents: {html}");
    assert!(all.iter().all(|c| !c.contains("Setup")), "{html}");
    for c in &all {
        // Fine is shown too: every cell green, with its dot, a word, a
        // line and a link.
        assert!(c.starts_with("good"), "{c}");
        assert!(c.contains(r#"<span class="state-dot" aria-hidden="true">"#));
        let word = between(c, r#"<strong class="v">"#, "</strong>");
        assert!(word.len() > r#"<strong class="v">"#.len(), "a word: {c}");
        assert!(c.contains(r#"<span class="s">"#) && c.contains(r#"href="/p/p1/"#));
    }
    assert!(all[1].contains("Release v2") && all[1].contains("Healthy"));
    // Trouble: each cell says it in words, not only in red.
    let bad = Board {
        alerts: Some(status("down", &["down", "job:backup:failed"])),
        latest_release: Some(found(80, "regressed")),
        setup: Some((1, 3)),
        ..fine.clone()
    };
    let all = cells(&page(&bad));
    let words = ["Down", "Regressed", "2 open", "1 of 3 done"];
    for (c, w) in all.iter().zip(words) {
        assert!(!c.starts_with("good"), "{c}");
        assert!(
            c.contains(&format!(r#"<strong class="v">{w}</strong>"#)),
            "{w}: {c}"
        );
    }
    assert!(
        all[1].contains("hits &lt;an&gt; error") && all[1].contains("by claude"),
        "the finding's reason and author, escaped: {}",
        all[1]
    );
    // Nobody concluded: said, with the numbers and no colour (#1145).
    let open = Board {
        latest_release: Some(compared(80)),
        ..fine.clone()
    };
    let all = cells(&page(&open));
    assert!(all[1].starts_with("muted"), "{}", all[1]);
    assert!(all[1].contains("Not analysed yet"), "{}", all[1]);
    assert!(
        all[1].contains("Sessions with errors") && all[1].contains("n 500 → 400"),
        "{}",
        all[1]
    );
    // A share link keeps the state, not Setup nor the links.
    let shared = shared_page(&bad);
    let all = cells(&shared);
    assert_eq!(all.len(), 3, "{shared}");
    assert!(
        all.iter()
            .all(|c| !c.contains("Setup") && !c.contains("href="))
    );
    // As many columns as 190 px allow, and two a row on a phone (five
    // stacked cells were about three phone screens).
    assert!(
        crate::CSS
            .contains("grid-template-columns: repeat(auto-fit, minmax(min(190px, 100%), 1fr))")
    );
    assert!(crate::CSS.contains(".now { grid-template-columns: repeat(2, minmax(0, 1fr)); }"));
}

/// Missing traffic is not an outage (#1151, D-196): the app stays up, and
/// the open incident is a warning, not an alarm.
#[test]
fn an_app_without_traffic_is_up_with_an_open_incident() {
    let b = Board {
        alerts: Some(status("up", &["traffic"])),
        ..full()
    };
    let all = cells(&page(&b));
    let app = all.iter().find(|c| c.contains("Its checks pass"));
    assert!(app.is_some_and(|c| c.starts_with("good")), "{all:?}");
    let open = all.iter().find(|c| c.contains("1 open"));
    assert!(
        open.is_some_and(|c| c.starts_with("warn") && c.contains("Traffic stopped")),
        "{all:?}"
    );
}

#[test]
fn a_release_found_regressed_leads_and_its_card_is_not_repeated() {
    let b = Board {
        latest_release: Some(found(80, "regressed")),
        ..full()
    };
    let html = page(&b);
    assert_eq!(html.matches(r#"class="card lead""#).count(), 1);
    let lead = between(&html, r#"class="card lead""#, r#"class="card ranked""#);
    // The finding's words, escaped, with its author.
    assert!(lead.contains("Release regressed"), "{lead}");
    assert!(
        lead.contains("hits &lt;an&gt; error") && lead.contains("by claude"),
        "{lead}"
    );
    // The measures by layer, with their samples.
    assert!(
        lead.contains(r#"<div class="layers">"#) && lead.contains("Browser"),
        "{lead}"
    );
    assert!(lead.contains("n 500 → 400"), "{lead}");
    for action in ["Next step", "Errors on v2", "Full comparison"] {
        assert!(lead.contains(action), "{action}: {lead}");
    }
    assert!(
        !lead.contains("/tickets/new"),
        "no ticket button (D-166): {lead}"
    );
    // The release regression card is the lead now: not in the list.
    assert!(!html.contains(&b.insights[0].title), "no duplicate: {html}");
    let ranked = between(&html, r#"class="card ranked""#, "</ol>");
    assert_eq!(
        ranked.matches(r#"<li class="row">"#).count(),
        b.insights.len() - 1
    );
    assert!(ranked.contains(&b.insights[1].title), "{ranked}");
    assert!(html.contains(&format!(
        r#"<span class="count">{}</span>"#,
        b.insights.len()
    )));
    // The same numbers without a finding: the top insight leads (#1145).
    let healthy = Board {
        latest_release: Some(compared(80)),
        ..full()
    };
    let html = page(&healthy);
    let lead = between(&html, r#"class="card lead""#, r#"class="card ranked""#);
    assert!(
        lead.contains(&healthy.insights[0].title) && !lead.contains("Full comparison"),
        "{lead}"
    );
    // On a share link, the finding stays and its actions go.
    let shared = shared_page(&b);
    let lead = between(&shared, r#"class="card lead""#, r#"class="card ranked""#);
    assert!(
        lead.contains("Release v2") && !lead.contains("Create ticket"),
        "{lead}"
    );
}

#[test]
fn the_ranked_list_shows_four_rows_and_the_rest_on_demand() {
    let kinds = [
        "churn_point",
        "friction",
        "funnel_drop",
        "stick_driver",
        "value_moment",
        "slow_pages",
        "flag_win",
    ];
    let b = Board {
        insights: kinds.iter().map(|&k| insight(k, "x")).collect(),
        ..full()
    };
    let html = page(&b);
    let card = between(&html, r#"class="card ranked""#, "</details>");
    let (ranked, more) = card.split_once("<details").unwrap();
    assert_eq!(ranked.matches(r#"<li class="row">"#).count(), 4, "{ranked}");
    assert!(
        more.contains(&format!("Show all {}", kinds.len())),
        "{more}"
    );
    assert_eq!(
        more.matches(r#"<li class="row">"#).count(),
        kinds.len() - 5,
        "{more}"
    );
    // Four or fewer: no disclosure.
    let few = Board {
        insights: kinds.iter().take(5).map(|&k| insight(k, "x")).collect(),
        ..full()
    };
    assert!(!page(&few).contains("Show all"));
}

/// Get started's compact line tops the board while it is not done (#777).
#[test]
fn the_board_carries_get_started_while_it_is_not_done() {
    let p = ProjectInfo {
        id: "a",
        name: "A",
        key: "k",
    };
    let f = Filters::default();
    let mut b = Board {
        get_started: Some((2, 4)),
        ..Board::default()
    };
    let empty = board(&p, &b, &f, "http://x", &[], None, &[]).into_string();
    assert!(empty.contains("get-started-line") && empty.contains("2 of 4"));
    b.get_started = Some((4, 4));
    let done = board(&p, &b, &f, "http://x", &[], None, &[]).into_string();
    assert!(!done.contains("get-started-line"));
}

/// The Value tile names what it shows (D-165): task completion with
/// success events, else the share of sessions with a completed task, and
/// a share against another kind of share is not compared.
#[test]
fn the_value_tile_says_whether_it_is_task_completion() {
    let html = page(&full());
    let tiles = between(&html, r#"id="out-h""#, "</section>");
    assert!(
        tiles.contains("Task completion") && tiles.contains("started tasks"),
        "{tiles}"
    );
    let mut bare = full();
    bare.sessions.value = TaskValue::new(600, 300, false);
    let html = page(&bare);
    let tiles = between(&html, r#"id="out-h""#, "</section>");
    assert!(
        tiles.contains("Sessions with a completed task") && tiles.contains("no success event"),
        "{tiles}"
    );
    let value = between(tiles, "Sessions with a completed task", "</a>");
    assert!(!value.contains(r#"class="delta "#), "{value}");
}
