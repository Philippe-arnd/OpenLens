#![allow(clippy::unwrap_used)]

use openlens_engine::audience::Audience;
use openlens_engine::subtraction::Effort;
use openlens_engine::{FeatureBefore, FeatureUse, ShareChange, UnreadBlock};

use super::*;

const MAP: &str = "features:
  - { key: search, name: Search, success: found, entry: { routes: ['/s'] }, paths: ['src/s/**'] }
  - { key: export, name: Export, entry: { routes: ['/e'] } }
  - { key: tour, name: Tour, success: toured, entry: { routes: ['/t'] }, paths: ['src/t/**'] }
";

fn used(key: &str, name: &str, users: i64) -> FeatureUse {
    FeatureUse {
        key: key.into(),
        name: Some(name.into()),
        uses: users * 2,
        users,
        completed: users,
        completed_users: users / 2,
        user_days: users,
        share: Some(users as f64 / 100.0),
        success_rate: (users > 0).then_some(0.5),
        success_of: users,
        declared: true,
        before: None,
        no_before: None,
        success_unseen: false,
    }
}

fn board() -> Board {
    Board {
        features: vec![
            used("search", "Search", 74),
            used("export", "Export", 17),
            used("tour", "Tour", 0),
        ],
        ..Board::default()
    }
}

fn changed(key: &str, files: Result<i64, &str>) -> FeatureChanges {
    FeatureChanges {
        key: key.into(),
        name: key.into(),
        effort: files.ok().map(|files| Effort { releases: 1, files }),
        effort_unknown: files.err().map(str::to_owned),
    }
}

fn changes() -> Changes {
    Changes {
        days: 28,
        linked: true,
        releases: 3,
        releases_matched: 3,
        effort_unknown: None,
        features: vec![
            changed("search", Ok(4)),
            changed("export", Err("it declares no `paths`")),
            changed("tour", Ok(14)),
        ],
    }
}

fn page(board: &Board, changes: &Changes, order: FeatureOrder) -> String {
    features_page(&FeaturesView {
        p: &ProjectInfo {
            id: "p1",
            name: "Shop",
            key: "k",
        },
        f: &Filters::default(),
        board,
        map: &openlens_featuremap::parse(MAP).map.unwrap(),
        changes,
        order,
    })
    .into_string()
}

/// The list of the page.
fn list_of(html: &str) -> &str {
    let from = html.find("class=\"fcosts\"").unwrap();
    &html[from..from + html[from..].find("</section>").unwrap()]
}

/// The order of the names in the list.
fn order_of(html: &str) -> Vec<&str> {
    let mut all: Vec<(usize, &str)> = ["Search", "Export", "Tour"]
        .into_iter()
        .map(|n| (list_of(html).find(&format!("\">{n}</span>")).unwrap(), n))
        .collect();
    all.sort_unstable();
    all.into_iter().map(|(_, n)| n).collect()
}

/// A feature without a path in the map says why its changes are not known;
/// the others have theirs, and the drawing has only these.
#[test]
fn a_feature_without_a_path_says_why_its_changes_are_not_known() {
    let html = page(&board(), &changes(), FeatureOrder::Used);
    let list = list_of(&html);
    assert_eq!(
        list.matches("Its changes are not known").count(),
        1,
        "{list}"
    );
    let export = &list[list.find("Export").unwrap()..list.find("Tour").unwrap()];
    assert!(export.contains("it declares no <code>paths</code>"));
    assert!(export.contains("Not known") && export.contains("No end step"));
    // The list comes first, as on Home.
    let drawing = &html[html.find("fdots").unwrap()..];
    assert!(html.find("class=\"fcosts\"") < html.find("fdots"));
    let drawing = &drawing[..drawing.find("</section>").unwrap()];
    assert_eq!(drawing.matches("<title>").count(), 2, "{drawing}");
}

/// Without a known change, the reason and one link take the place of the
/// drawing, and the list stays.
#[test]
fn without_changes_the_reason_takes_the_place_of_the_drawing() {
    let unknown = Changes {
        linked: false,
        effort_unknown: Some("no repository is linked".into()),
        features: vec![changed("search", Err("no repository is linked"))],
        ..changes()
    };
    let html = page(&board(), &unknown, FeatureOrder::Used);
    assert!(html.contains("no repository is linked."), "{html}");
    assert!(html.contains("href=\"/p/p1/settings/install#others\">Link the repository"));
    assert!(!html.contains("fdots"));
    let list = list_of(&html);
    let each = "The changes to its code are not known.";
    assert_eq!(list.matches(each).count(), 3, "{list}");
    assert!(
        !list.contains("no repository") && !list.contains("Not known"),
        "said once: {list}"
    );
}

/// The features nobody used are last, with the engine's words; the other
/// order is a link.
#[test]
fn the_order_is_a_link_and_what_nobody_used_is_last() {
    let html = page(&board(), &changes(), FeatureOrder::Used);
    assert_eq!(order_of(&html), ["Search", "Export", "Tour"]);
    let tour = &list_of(&html)[list_of(&html).find("Tour").unwrap()..];
    assert!(tour.contains("Not used"), "{tour}");
    assert!(html.contains("order=changed"), "{html}");
    // Most changed first: the one whose changes are not known is last.
    let html = page(&board(), &changes(), FeatureOrder::parse(Some("changed")));
    assert_eq!(order_of(&html), ["Tour", "Search", "Export"]);
}

/// One or two people are counted, never shared out.
#[test]
fn a_solo_audience_gets_counts_and_no_drawing() {
    let solo = Board {
        audience: Audience::Solo,
        features: vec![
            used("search", "Search", 2),
            used("export", "Export", 1),
            used("tour", "Tour", 0),
        ],
        ..Board::default()
    };
    let html = page(&solo, &changes(), FeatureOrder::Used);
    assert!(!html.contains("fdots"));
    let list = list_of(&html);
    assert!(
        list.contains("2 people") && list.contains("1 person"),
        "{list}"
    );
    assert!(!list.contains('%'), "{list}");
}

/// A change has its points only when the engine says it is clear, and a period
/// before that could not be read is said.
#[test]
fn a_change_is_written_only_when_it_is_clear() {
    let mut b = board();
    let html = |b: &Board| page(b, &changes(), FeatureOrder::Used);
    for clear in [true, false] {
        b.features[0].before = Some(FeatureBefore {
            share_before: Some(0.6),
            share_change: Some(ShareChange {
                by: 0.14,
                range: None,
                clear: Some(clear),
            }),
            ..FeatureBefore::default()
        });
        assert_eq!(list_of(&html(&b)).contains("+14 pts"), clear);
    }
    b.unread = vec![UnreadBlock {
        block: openlens_engine::BoardBlock::FeatureMoves,
        reason: openlens_engine::UnreadReason::Error,
        error: String::new(),
    }];
    assert!(html(&b).contains("The period before could not be read"));
}

#[test]
fn a_project_without_a_map_gets_the_text_for_its_agent() {
    let html = features_without_map(&ProjectInfo {
        id: "p1",
        name: "Shop",
        key: "k",
    })
    .into_string();
    assert!(html.contains("openlens.features.yaml for Shop"), "{html}");
    assert!(html.contains("href=\"/p/p1/map\""));
}
