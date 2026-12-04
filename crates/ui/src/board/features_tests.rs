//! The Focus board's Features table (#618, #612): completion, task
//! time, role bars and the columns left out, split from `tests.rs` to
//! keep each file under 1000 lines (#307).

use super::tests::{between, full, insight, page};
use super::*;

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
fn a_feature_nobody_used_shows_no_completion_even_with_successes() {
    // Its success event fires elsewhere in the app, without the entry.
    let b = Board {
        features: vec![used("export", 40, 10), used("billing", 0, 12)],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    let billing = column_cell(&html, "billing", "Completion");
    assert!(!billing.contains('%'), "{billing}");
    assert!(column_cell(&html, "export", "Completion").contains('%'));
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
