//! The Focus board's What people use most and Most done tasks (#618,
//! #612, #1059), split from `tests.rs` to keep each file under 1000
//! lines (#307).

use super::tests::{between, curves, full, page};
use super::*;
use crate::analysed::finding;
use openlens_engine::analysed::Analysed;
use openlens_engine::findings::Kind;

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
        share: None,
        success_rate: (users > 0).then(|| (completed_users as f64 / users as f64).min(1.0)),
        success_of: users,
        declared: true,
        before: None,
        no_before: None,
    }
}

/// The Most done tasks card of `html`.
fn tasks(html: &str) -> &str {
    between(html, "Most done tasks", "</section>")
}

/// The row of `key` in the What people use most table.
fn row<'a>(html: &'a str, key: &str) -> &'a str {
    let table = between(html, r#"id="use-h""#, "</table>");
    let at = table
        .find(&format!("/features/{key}"))
        .unwrap_or_else(|| panic!("no {key} row: {table}"));
    between(&table[at..], "/features/", "</tr>")
}

#[test]
fn a_feature_nobody_used_is_no_done_task_even_with_successes() {
    // Its success event fires elsewhere in the app, without the entry.
    let b = Board {
        features: vec![used("export", 40, 10), used("billing", 0, 12)],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    let card = tasks(&html);
    assert!(card.contains("/features/export"), "{card}");
    assert!(!card.contains("billing"), "{card}");
    // Its share of users who succeed: 10 of 40.
    assert!(card.contains("25%"), "{card}");
}

#[test]
fn a_success_every_user_reaches_is_listed_and_its_finding_named() {
    // Home's success is its page view: every user reaches it at once.
    let b = Board {
        features: vec![used("export", 40, 10), used("home", 40, 40)],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    let card = tasks(&html);
    // A real task shows how often it succeeds.
    assert!(card.contains("25%"), "{card}");
    // Everyone reached home's: the number is given, and what to check
    // (D-253).
    assert!(card.contains("/features/home?"), "{card}");
    assert!(card.contains("every user reached"), "{card}");
    // It links to the Map health finding, which carries that anchor.
    let prefix = "href=\"/p/p1/features#";
    let at = card.find(prefix).unwrap() + prefix.len();
    let anchor = &card[at..at + card[at..].find('"').unwrap()];
    let h = openlens_engine::MapHealth {
        findings: vec![openlens_engine::maphealth::Finding {
            kind: "success_always",
            level: "info",
            feature: Some("home".into()),
            message: "every user reaches it".into(),
            evidence: "40 of 40".into(),
            numbers: openlens_engine::maphealth::Numbers::share(40, 40),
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
    // The shared board, without a login, names it and drops the link.
    let shared = render_shared(|| features::features("p1", &Filters::default(), &b)).into_string();
    assert!(!shared.contains("/features#"), "{shared}");
    assert!(tasks(&shared).contains("home"), "{shared}");
}

#[test]
fn the_most_used_features_come_first_with_what_was_concluded_of_them() {
    let said = vec![
        finding(Kind::Feature, "reports", "painful"),
        finding(Kind::Feature, "export", "healthy"),
        finding(Kind::Release, "v2", "regressed"),
    ];
    let b = Board {
        features: vec![
            used("home", 140, 20),
            used("reports", 110, 30),
            used("search", 90, 10),
            used("export", 40, 10),
            used("tags", 30, 10),
            used("labels", 20, 10),
            used("billing", 0, 0),
        ],
        analysed: Analysed::of(said, "production"),
        ..full()
    };
    let html = page(&b);
    let table = between(&html, r#"id="use-h""#, "</table>");
    // Five, the most used first; neither the sixth nor the unused one.
    let at = |k: &str| table.find(&format!("/features/{k}"));
    assert!(at("home") < at("reports") && at("reports") < at("export"));
    assert!(at("tags").is_some());
    assert!(at("labels").is_none() && at("billing").is_none(), "{table}");
    // Each row carries its finding's word as a chip.
    for key in ["reports", "export"] {
        let x = b.features.iter().find(|x| x.key == key).unwrap();
        let first = &b.feature_signals(x)[0];
        assert!(row(&html, key).contains(&first.label), "{key}");
    }
    // The declared feature nobody used is named under the list.
    let foot = between(&html, "Not used", "</p>");
    assert!(
        foot.contains("Not used") && foot.contains("/features/billing"),
        "{foot}"
    );
    // A feature nobody concluded on has no tag, nor has the release's.
    assert!(!row(&html, "home").contains(r#"class="tag "#));
    // Every feature is one link away.
    assert!(
        between(&html, r#"id="use-h""#, "</div>").contains(">All features</a>"),
        "{html}"
    );
}

#[test]
fn each_feature_compares_its_users_with_the_days_before() {
    let mut b = Board {
        features: vec![
            used("grew", 90, 10),
            used("doubled", 80, 10),
            used("steady", 60, 10),
            used("fell", 30, 10),
            used("fresh", 20, 10),
        ],
        ..full()
    };
    let mut c = curves(10);
    for (key, before) in [
        ("grew", 88),
        ("doubled", 30),
        ("steady", 60),
        ("fell", 60),
        ("fresh", 0),
    ] {
        c.features.push(openlens_engine::FeatureCurve {
            key: key.into(),
            daily: (0..20).collect(),
            now: b
                .features
                .iter()
                .find(|x| x.key == key)
                .map_or(0, |x| x.users),
            before,
            ..Default::default()
        });
    }
    b.curves = Some(c);
    let html = page(&b);
    let cell = |key: &str| between(row(&html, key), r#"<td class="num">"#, "</td>").to_owned();
    // A small move is given too, and a count wears no colour.
    assert!(cell("grew").contains("↑ 2%"), "{}", cell("grew"));
    for key in ["grew", "doubled", "steady", "fell", "fresh"] {
        let c = cell(key);
        assert!(!c.contains("good") && !c.contains("bad"), "{key}: {c}");
    }
    assert!(cell("doubled").contains("× more"), "{}", cell("doubled"));
    assert!(cell("steady").contains("Same"), "{}", cell("steady"));
    assert!(cell("fell").contains('↓'));
    assert!(cell("fresh").contains("New"), "{}", cell("fresh"));
    // Each row draws its curve.
    assert!(row(&html, "grew").contains(r#"<svg class="spl""#));
    // No curve to compare with: a dash, not a change.
    b.curves = None;
    let html = page(&b);
    let grew = between(row(&html, "grew"), r#"<td class="num">"#, "</td>");
    assert!(grew.contains('—') && !grew.contains('↑'), "{grew}");
}

/// With anonymous users, 1.43 users a day then 1.57 are shown as 1 and 2: 10%
/// more, and not twice as many.
#[test]
fn a_feature_changes_as_its_averages_did_before_they_were_rounded() {
    let mut b = Board {
        features: vec![used("search", 2, 10)],
        ..full()
    };
    let change = |b: &mut Board, change| {
        let mut c = curves(10);
        c.features.push(openlens_engine::FeatureCurve {
            key: "search".into(),
            daily: (0..20).collect(),
            now: 2,
            before: 1,
            change,
        });
        b.curves = Some(c);
        between(row(&page(b), "search"), r#"<td class="num">"#, "</td>").to_owned()
    };
    assert!(change(&mut b, None).contains("2× more"));
    let said = change(&mut b, Some(0.1));
    assert!(said.contains("↑ 10%"), "{said}");
}

/// #1165: a feature only visitors use has uses and no user: it is neither
/// in the list of what users use, nor called unused.
#[test]
fn a_feature_only_visitors_use_is_not_called_unused() {
    let mut tour = used("tour", 0, 0);
    tour.uses = 12;
    let b = Board {
        features: vec![used("export", 40, 10), tour],
        ..full()
    };
    let html = features::features("p1", &Filters::default(), &b).into_string();
    assert!(!html.contains("/features/tour"), "{html}");
    assert!(!html.contains("Not used"), "{html}");
}

/// #1080 (D-172): the map expects an occasional feature to be quiet. The
/// line names the other unused ones, whichever the map declares first.
#[test]
fn the_unused_line_leaves_out_what_the_map_expects_to_be_quiet() {
    let block = |keys: &[&str]| {
        let b = Board {
            features: std::iter::once(used("home", 140, 20))
                .chain(keys.iter().map(|k| used(k, 0, 0)))
                .collect(),
            quiet: vec![("year-end-report".to_owned(), "occasional")],
            ..full()
        };
        features::features("p1", &Filters::default(), &b).into_string()
    };
    for keys in [["year-end-report", "export"], ["export", "year-end-report"]] {
        let html = block(&keys);
        let foot = between(&html, "Not used", "</p>");
        assert!(foot.contains("/features/export"), "{keys:?}: {foot}");
        assert!(!foot.contains("year-end-report"), "{keys:?}: {foot}");
    }
    let html = block(&["year-end-report"]);
    assert!(!html.contains("Not used"), "{html}");
}
