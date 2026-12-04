//! The Focus board's tests (#543 adds the v2 ones at the end).

use super::*;
use openlens_engine::{BoardWindow, Insight, Period, ReleaseRow, RetentionRow, Sessions};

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
    // One line under the title (#588), the users in the chart card.
    let head = subtitle(&b, &Filters::default(), "everyone").into_string();
    assert!(head.contains("Since v2.1 (4 days)"), "{head}");
    assert!(head.contains("compared with the 4 days before."), "{head}");
    let users = b.window.as_ref().map(window_users).unwrap_or_default();
    assert_eq!(users, "12 users, +20% against the 4 days before");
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
    // The window's users moved to the active users card.
    let au = between(&html, r#"id="au-h""#, "</section>");
    assert!(
        au.contains("144 users, -4% against the 10 days before"),
        "{au}"
    );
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
    let order = [
        r#"class="card lead""#,
        r#"class="card ranked""#,
        r#"id="out-h""#,
        r#"id="au-h""#,
        r#"id="feat-h""#,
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

fn insight(kind: &'static str, subject: &str) -> Insight {
    Insight {
        kind,
        title: format!("{kind} title"),
        evidence: format!("{kind} evidence"),
        next_step: format!("{kind} next step"),
        score: 1.0,
        subject: subject.into(),
        figure: None,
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
                sessions: 623,
                error_rate: 0.334,
                avg_secs: 237.0,
                bounce_rate: 0.0,
                tasks_per_session: 2.48,
            },
            ReleaseRow {
                release: "v1".into(),
                first_seen: "2026-09-03T10:00:00Z".into(),
                users: 300,
                sessions: 4814,
                error_rate: 0.029,
                avg_secs: 272.0,
                bounce_rate: 0.032,
                tasks_per_session: 2.76,
            },
        ],
        retention_trend: openlens_engine::retention_trend(&cohorts()),
        retention: cohorts(),
        ..Board::default()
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
    assert!(lead.contains("Create ticket"), "{lead}");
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
fn a_bigger_day_has_a_taller_bar() {
    let series: Vec<(String, i64)> = [8, 80, 40, 0, 79]
        .iter()
        .enumerate()
        .map(|(i, n)| (format!("2026-11-{:02}", i + 10), *n))
        .collect();
    let html = charts::dau_chart(&series).into_string();
    let heights: Vec<f64> = html
        .split(" height=\"")
        .skip(1)
        .map(|s| s.split('"').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(heights.len(), series.len(), "{html}");
    for (i, (_, a)) in series.iter().enumerate() {
        for (j, (_, b)) in series.iter().enumerate() {
            if a > b {
                assert!(heights[i] > heights[j], "{a} vs {b}: {heights:?}");
            }
        }
    }
    assert!(
        html.contains("<title>2026-11-11: 80 users</title>"),
        "{html}"
    );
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
        assert!(!html.contains("<script"), "{html}");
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
    assert!(shared.contains(&b.insights[0].title) && shared.contains("Outcomes"));
    for needle in [
        "/tickets/new",
        "Create ticket",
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

/// A feature used by `users`, `completed_users` of whom reached its
/// declared success event.
pub(super) fn used(key: &str, users: i64, completed_users: i64) -> openlens_engine::FeatureUse {
    openlens_engine::FeatureUse {
        key: key.into(),
        name: None,
        uses: users * 3,
        users,
        completed: completed_users,
        completed_users,
        user_days: users,
        declared: true,
    }
}

#[test]
fn a_success_that_fires_on_entry_shows_no_task_time_but_its_finding() {
    let task = |feature: &str, median_secs: f64| openlens_engine::TaskTime {
        feature: feature.into(),
        median_secs,
        p90_secs: median_secs * 2.0,
        tasks: 40,
    };
    // Home's success is its page view: every user reaches it at once.
    let b = Board {
        features: vec![used("export", 40, 10), used("home", 40, 40)],
        task_times: vec![task("export", 60.0), task("home", 0.0)],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    let cell = |key: &str| column_cell(&html, key, "Completion");
    let (export, home) = (cell("export"), cell("home"));
    // The same table still times a real task and shows its completion.
    assert!(
        export.contains("Task time") && export.contains('%'),
        "{export}"
    );
    assert!(!home.contains("Task time"), "{home}");
    assert!(!home.contains('%'), "no completion either: {home}");
    // It links to the Map health finding, which carries that anchor.
    let prefix = "href=\"/p/p1/features#";
    let at = home.find(prefix).unwrap() + prefix.len();
    let anchor = &home[at..at + home[at..].find('"').unwrap()];
    let h = openlens_engine::MapHealth {
        findings: vec![openlens_engine::maphealth::Finding {
            kind: "success_always",
            level: "warning",
            feature: Some("home".into()),
            message: "every user reaches it".into(),
            evidence: "40 of 40".into(),
            fix: None,
            impact: 40,
        }],
        ..openlens_engine::MapHealth::default()
    };
    let health = crate::features::map_health("p1", &h).into_string();
    assert!(
        health.contains(&format!("id=\"{anchor}\"")),
        "{anchor} in {health}"
    );
    // The shared board, without a login, keeps the dash and drops the link.
    let shared = render_shared(|| features::features("p1", &Filters::default(), &b)).into_string();
    assert!(!shared.contains("/features#"), "{shared}");
    assert!(!shared.contains("Task time: median 0"), "{shared}");
}

/// The cell of `key`'s row under the `header` column of the Features
/// table (the columns that vary are the only ones drawn).
fn column_cell(html: &str, key: &str, header: &str) -> String {
    let head = between(html, "<thead><tr>", "</tr>");
    // One piece per header cell, the Feature column first.
    let col = head
        .split("</th>")
        .position(|h| h.contains(header))
        .unwrap_or_else(|| panic!("no {header} column: {head}"));
    // The link carries the board's filters (`?env=…`) or none.
    let at = [format!("/features/{key}\""), format!("/features/{key}?")]
        .iter()
        .find_map(|m| html.find(m.as_str()))
        .unwrap_or_else(|| panic!("no {key} row: {html}"));
    let row = between(&html[at..], "/features/", "</tr>");
    // Column 0 is the feature, the row's header; the others are cells.
    let td = row.split("<td").nth(col).unwrap_or_else(|| panic!("{row}"));
    format!("<td{td}")
}

#[test]
fn the_features_table_tags_each_feature_with_its_insights_and_lists_the_unused() {
    let mut blind = insight("role_blind_spot", "admin:reports");
    blind.figure = Some(0.0);
    let mut stick = insight("stick_driver", "export");
    stick.figure = Some(5.2);
    let b = Board {
        features: vec![
            used("home", 140, 20),
            used("reports", 110, 30),
            used("export", 40, 10),
            openlens_engine::FeatureUse {
                users: 0,
                uses: 0,
                ..used("billing", 0, 0)
            },
        ],
        insights: vec![blind, stick, insight("release_regression", "v2")],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    for key in ["reports", "export", "billing"] {
        let x = b.features.iter().find(|x| x.key == key).unwrap();
        let signals = b.feature_signals(x);
        assert!(!signals.is_empty(), "{key}");
        let tags = column_cell(&html, key, "Signals");
        for s in &signals {
            assert!(tags.contains(&s.label), "{} on {key}: {tags}", s.label);
        }
    }
    // The unused feature is a row of its own, tagged as such.
    let billing = column_cell(&html, "billing", "Signals");
    assert!(billing.contains("Not used"), "{billing}");
    // A card about a release tags no feature.
    let home = column_cell(&html, "home", "Signals");
    assert!(!home.contains(r#"class="tag "#), "{home}");
    // Rows with a signal come before the most adopted feature without one.
    let at = |k: &str| {
        [format!("/features/{k}\""), format!("/features/{k}?")]
            .iter()
            .find_map(|m| html.find(m.as_str()))
            .unwrap()
    };
    assert!(at("reports") < at("home") && at("export") < at("home"));
    // The old blocks are gone from the board.
    let page = page(&b);
    for gone in ["Feature pulse", "Who uses what", "Never used"] {
        assert!(!page.contains(gone), "{gone}");
    }
}

#[test]
fn role_bars_are_svg_with_a_text_alternative_and_a_dash_at_zero() {
    let role = |r: &str, users| openlens_engine::RoleUsers {
        role: Some(r.into()),
        users,
    };
    let b = Board {
        features: vec![used("reports", 30, 10), used("search", 40, 10)],
        roles: vec![role("member", 30), role("admin", 10)],
        role_features: vec![
            ("member".into(), "reports".into(), 29),
            ("member".into(), "search".into(), 30),
            ("admin".into(), "search".into(), 10),
        ],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    assert!(!html.contains(" style="), "{html}");
    let reports = column_cell(&html, "reports", "admin");
    let search = column_cell(&html, "search", "admin");
    for bars in [&reports, &search] {
        assert!(bars.contains(r#"role="img""#), "{bars}");
        assert!(
            bars.contains("<title>member ") && bars.contains("admin "),
            "{bars}"
        );
    }
    // Admins never used reports: a red dash there, none on search.
    assert!(reports.contains(r#"class="z""#), "{reports}");
    assert!(!search.contains(r#"class="z""#), "{search}");
}

#[test]
fn a_column_with_the_same_value_on_every_row_is_left_out() {
    // Half of each feature's users complete it; their counts differ.
    let b = Board {
        features: vec![used("reports", 40, 20), used("search", 20, 10)],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    let head = between(&html, "<thead>", "</thead>");
    assert!(!head.contains("Completion"), "{head}");
    assert!(
        head.contains("Users") && head.contains("Adoption"),
        "{head}"
    );
    // With one completion that differs, the column comes back.
    let b = Board {
        features: vec![used("reports", 40, 20), used("search", 20, 5)],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    assert!(between(&html, "<thead>", "</thead>").contains("Completion"));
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
    let b = Board {
        retention_trend: openlens_engine::retention_trend(&rows),
        retention: rows,
        ..full()
    };
    let html = page(&b);
    let line = between(&html, r#"id="ret-h""#, "</section>");
    let bars = between(line, r#"<svg class="spark cohorts""#, "</svg>");
    assert_eq!(bars.matches("<rect").count(), 4, "{bars}");
    assert!(!bars.contains(&pct(0.9)), "{bars}");
    // Two cohorts: the line names both, no bars.
    let two = between(&page(&full()), r#"id="ret-h""#, "</section>").to_owned();
    assert!(!two.contains("spark cohorts"), "{two}");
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
        task_sessions: sessions / 2,
        tasks: sessions,
        avg_secs: 60.0,
        ..openlens_engine::verdict::Side::default()
    }
}

/// v2 judged against v1 by the engine: `bad` of its 400 sessions hit an
/// error (v1: 10 of 500).
pub(super) fn judged(bad: i64) -> openlens_engine::board_verdict::LatestRelease {
    let r = openlens_engine::verdict::compare(
        "production",
        &side("v2", 120, 400, bad),
        Some(&side("v1", 150, 500, 10)),
        30,
        &[],
    );
    openlens_engine::board_verdict::LatestRelease::Judged(Box::new(r))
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
    }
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

#[test]
fn the_status_strip_says_each_state_in_a_word_and_stays_when_all_is_fine() {
    let fine = Board {
        alerts: Some(status("up", &[])),
        latest_release: Some(judged(8)),
        setup: Some((3, 3)),
        map_version: Some(1),
        ..full()
    };
    let html = page(&fine);
    // Before what to focus on, after the page head.
    assert!(html.find(r#"class="card now""#) < html.find(r#"class="card lead""#));
    let all = cells(&html);
    assert_eq!(
        all.len(),
        4,
        "App, Latest release, Incidents, Setup: {html}"
    );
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
        alerts: Some(status("down", &["traffic", "job:backup:failed"])),
        latest_release: Some(judged(80)),
        setup: Some((1, 3)),
        ..fine.clone()
    };
    let all = cells(&page(&bad));
    let words = ["Traffic stopped", "Regressed", "2 open", "1 of 3 done"];
    for (c, w) in all.iter().zip(words) {
        assert!(!c.starts_with("good"), "{c}");
        assert!(
            c.contains(&format!(r#"<strong class="v">{w}</strong>"#)),
            "{w}: {c}"
        );
    }
    assert!(
        all[1].contains("Sessions with errors"),
        "the worst reason: {}",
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
    // The cells stack on a phone: as many columns as 190 px allow.
    assert!(
        crate::CSS
            .contains("grid-template-columns: repeat(auto-fit, minmax(min(190px, 100%), 1fr))")
    );
}

#[test]
fn a_regressed_release_leads_as_its_verdict_and_its_card_is_not_repeated() {
    let b = Board {
        latest_release: Some(judged(80)),
        ..full()
    };
    let html = page(&b);
    assert_eq!(html.matches(r#"class="card lead""#).count(), 1);
    let lead = between(&html, r#"class="card lead""#, r#"class="card ranked""#);
    // A headline in plain words, from the worst check.
    assert!(lead.contains("Release regressed"), "{lead}");
    assert!(
        lead.contains("Since v2, one session in five hits an error"),
        "{lead}"
    );
    // The checks by layer, the worse one said in words.
    assert!(
        lead.contains(r#"<div class="layers">"#) && lead.contains("Browser"),
        "{lead}"
    );
    assert!(lead.contains(r#"aria-label="worse""#), "{lead}");
    for action in ["Next step", "Create ticket", "Errors on v2", "Full verdict"] {
        assert!(lead.contains(action), "{action}: {lead}");
    }
    assert!(
        lead.contains("/tickets/new?kind=release&amp;subject=production%3Av2"),
        "{lead}"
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
    // A healthy release: the top insight leads, as before.
    let healthy = Board {
        latest_release: Some(judged(8)),
        ..full()
    };
    let html = page(&healthy);
    let lead = between(&html, r#"class="card lead""#, r#"class="card ranked""#);
    assert!(
        lead.contains(&healthy.insights[0].title) && !lead.contains("Full verdict"),
        "{lead}"
    );
    // On a share link, the verdict stays and its actions go.
    let shared = shared_page(&b);
    let lead = between(&shared, r#"class="card lead""#, r#"class="card ranked""#);
    assert!(
        lead.contains("Since v2") && !lead.contains("Create ticket"),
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
