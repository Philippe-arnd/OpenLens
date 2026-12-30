//! What people use on Home (#1315), and what the Features page shows of the
//! board: the unused features and the most done tasks (#612, #1059).

use super::tests::{between, full, page, shared_page};
use super::*;
use openlens_engine::ranges::Range;
use openlens_engine::{FeatureBefore, FeatureMoves, FeatureUse, ShareChange};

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
        share: Some(users as f64 / 144.0),
        success_rate: (users > 0).then(|| (completed_users as f64 / users as f64).min(1.0)),
        success_of: users,
        declared: true,
        before: None,
        no_before: None,
        success_unseen: false,
    }
}

/// `x`, of whom the share before was `before`.
fn since(x: FeatureUse, before: f64, clear: Option<bool>) -> FeatureUse {
    let by = x.share.unwrap() - before;
    let range = Range {
        low: by - 0.05,
        high: by + 0.05,
    };
    FeatureUse {
        before: Some(FeatureBefore {
            users_before: 50,
            share_before: Some(before),
            completed_users_before: None,
            finished_before: None,
            share_change: Some(ShareChange {
                by,
                range: clear.map(|_| range),
                clear,
            }),
            finished_change: None,
        }),
        ..x
    }
}

fn with(features: Vec<FeatureUse>) -> Board {
    Board { features, ..full() }
}

/// The card of `html`.
fn card(html: &str) -> &str {
    between(html, r#"id="use-h""#, "</section>")
}

/// Five at most, the largest share first; two equal ones keep their order.
#[test]
fn the_most_used_features_come_first() {
    let b = with(vec![
        used("reports", 110, 30),
        used("home", 140, 20),
        used("tags", 30, 10),
        used("export", 30, 10),
        used("search", 90, 10),
        used("labels", 20, 10),
        used("billing", 0, 0),
    ]);
    let html = page(&b);
    let c = card(&html);
    let at = |k: &str| {
        c.find(&format!("/features/{k}?"))
            .unwrap_or_else(|| panic!("{k}: {c}"))
    };
    for w in ["home", "reports", "search", "tags", "export"].windows(2) {
        assert!(at(w[0]) < at(w[1]), "{w:?}: {c}");
    }
    assert_eq!(c.matches(r#"class="fline""#).count(), 5);
    assert!(!c.contains("/features/labels") && !c.contains("/features/billing"));
    // The link says how many the map has, the unused one too.
    assert!(c.contains(&format!(">All {} features</a>", b.features.len())));
}

/// Fewer than five: no empty line. None used: said.
#[test]
fn a_short_list_has_no_empty_line() {
    let html = page(&with(vec![used("export", 40, 10), used("tags", 0, 0)]));
    assert_eq!(card(&html).matches(r#"class="fline""#).count(), 1);
    let html = page(&with(vec![used("export", 0, 0)]));
    assert!(card(&html).contains("No feature was used in this period."));
    assert!(!card(&html).contains(r#"class="fline""#));
}

/// The points of a change show only when the engine calls it clear.
#[test]
fn a_change_that_is_not_clear_has_no_points() {
    let of = |clear| page(&with(vec![since(used("export", 72, 10), 0.4, clear)]));
    let html = of(Some(true));
    assert!(card(&html).contains(" pts"), "{html}");
    assert!(!card(&html).contains("too small to call"));
    let html = of(Some(false));
    assert!(!card(&html).contains(" pts"), "{html}");
    assert!(card(&html).contains("The difference is too small to call."));
    let html = of(None);
    assert!(!card(&html).contains(" pts"), "{html}");
    // Nothing before: no arrow, no share before.
    let html = page(&with(vec![used("export", 72, 10)]));
    assert!(!card(&html).contains(" pts") && !card(&html).contains("trend-arrow"));
}

/// The sentence names the clear changes only, by the name on the map.
#[test]
fn one_sentence_says_what_grew_and_what_fell() {
    let mut b = with(vec![used("export", 72, 10), used("reports", 60, 10)]);
    b.features[0].name = Some("Export to PDF".into());
    let mut said = |grew: Option<&str>, fell: Option<&str>| {
        b.feature_moves = Some(FeatureMoves {
            grew: grew.map(Into::into),
            fell: fell.map(Into::into),
        });
        page(&b)
    };
    for (grew, fell, words) in [
        (
            Some("export"),
            Some("reports"),
            "Export to PDF grew the most, reports fell the most.",
        ),
        (Some("export"), None, "Export to PDF grew the most."),
        (None, Some("reports"), "reports fell the most."),
        (None, None, "No clear change in this period."),
    ] {
        let html = said(grew, fell);
        assert!(html.contains(words), "{words}: {}", card(&html));
    }
    // No period before: nothing to say of it.
    b.feature_moves = None;
    let html = page(&b);
    assert!(!html.contains("the most.") && !html.contains("No clear change in"));
}

/// How many people, of how many; with anonymous users, on an average day.
#[test]
fn a_line_says_how_many_people() {
    let mut b = with(vec![used("export", 72, 10)]);
    let html = page(&b);
    assert!(card(&html).contains("export: 72 of 144 people."), "{html}");
    b.population = Some(openlens_engine::population::Population {
        people: Some(50),
        share_of_daily_users: None,
        note: "Based on them.".into(),
    });
    let html = page(&b);
    assert!(card(&html).contains("72 of 144 people on an average day."));
}

/// A shared page has the features and no link.
#[test]
fn a_shared_page_links_no_feature() {
    let b = with(vec![used("export", 72, 10)]);
    assert!(card(&page(&b)).contains("/features/export"));
    let html = shared_page(&b);
    let c = card(&html);
    assert!(c.contains("export") && !c.contains("<a "), "{c}");
}

#[test]
fn a_feature_nobody_used_is_no_done_task_even_with_successes() {
    // Its success event fires elsewhere in the app, without the entry.
    let b = Board {
        features: vec![used("export", 40, 10), used("billing", 0, 12)],
        ..full()
    };
    let html = tasks::tasks("p1", &Filters::default(), &b).into_string();
    let card = &html;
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
    let html = tasks::tasks("p1", &Filters::default(), &b).into_string();
    let card = &html;
    // A real task shows how often it succeeds.
    assert!(card.contains("25%"), "{card}");
    // Everyone reached home's: the number is given, and what to check
    // (D-253).
    assert!(card.contains("/features/home?"), "{card}");
    assert!(card.contains("every user reached"), "{card}");
    // It links to the Map health finding, which carries that anchor.
    let prefix = "href=\"/p/p1/map#";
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
    let shared = render_shared(|| tasks::tasks("p1", &Filters::default(), &b)).into_string();
    assert!(!shared.contains("/map#"), "{shared}");
    assert!(shared.contains("home"), "{shared}");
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
    assert!(!page(&b).contains("/features/tour"));
    let unused = tasks::unused("p1", &Filters::default(), &b).into_string();
    assert!(unused.is_empty(), "{unused}");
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
        tasks::unused("p1", &Filters::default(), &b).into_string()
    };
    for keys in [["year-end-report", "export"], ["export", "year-end-report"]] {
        let html = block(&keys);
        let foot = &html;
        assert!(foot.contains("/features/export"), "{keys:?}: {foot}");
        assert!(!foot.contains("year-end-report"), "{keys:?}: {foot}");
    }
    let html = block(&["year-end-report"]);
    assert!(html.is_empty(), "{html}");
}
