//! What Home says when a number is missing (#1206, D-269, #1316): a block
//! that could not be read, the first days, no feature map.

use openlens_engine::churn::{Daily, State};
use openlens_engine::{BoardWindow, ChurnLine, UnreadBlock, UnreadReason};

use super::measures_tests::explained;
use super::tests::{between, full, page, shared_page};
use super::*;

/// D-313: a board that could not be computed again says why, to the people
/// of the project. A share link shows the page as it was.
#[test]
fn a_board_that_could_not_be_computed_again_says_why() {
    let b = full();
    assert!(!page(&b).contains("could not be computed again"));
    for why in [
        UnreadReason::TimeLimit,
        UnreadReason::Memory,
        UnreadReason::Error,
    ] {
        let stuck = Board {
            refresh_failed: Some(why),
            ..b.clone()
        };
        let html = page(&stuck);
        let said = between(&html, "could not be computed again: ", "</p>");
        assert!(said.contains(why.words()), "{said}");
        assert_eq!(shared_page(&stuck), shared_page(&b));
    }
}

/// `b` without `block`, as the engine leaves it.
fn without(b: &Board, block: BoardBlock) -> Board {
    let mut b = b.clone();
    match block {
        BoardBlock::Curves => b.curves = None,
        BoardBlock::Movement => b.movement = None,
        BoardBlock::TopErrors => b.top_errors = None,
        BoardBlock::Performance => b.performance = None,
        BoardBlock::Churn => b.churn = None,
        BoardBlock::FeatureMoves => b.feature_moves = None,
        BoardBlock::CaptureCoverage => b.capture_coverage = None,
        other => panic!("{other:?} is not on Home"),
    }
    b.unread = vec![UnreadBlock {
        block,
        reason: UnreadReason::TimeLimit,
        error: "table secret_9 not found".into(),
    }];
    b
}

/// Each block says it in its own place, and the four tiles stay. Why it
/// could not be read is for the people of the project, the error itself for
/// the log of the server.
#[test]
fn a_block_that_could_not_be_read_says_so_in_its_place() {
    let mut b = explained();
    b.features = vec![super::features_tests::used("export", 40, 10)];
    for (block, place) in [
        (BoardBlock::Curves, r#"id="p-people""#),
        (BoardBlock::Curves, r#"id="p-errors""#),
        (BoardBlock::Movement, r#"id="p-people""#),
        (BoardBlock::TopErrors, r#"id="p-errors""#),
        (BoardBlock::Performance, r#"id="p-performance""#),
        (BoardBlock::Churn, r#"id="p-churn""#),
        (BoardBlock::FeatureMoves, r#"id="use-h""#),
    ] {
        let html = page(&without(&b, block));
        let part = between(&html, place, "</section>");
        let why = UnreadReason::TimeLimit.words();
        assert!(
            part.contains(&format!("Could not be read now: {why}.")),
            "{block:?}: {part}"
        );
        assert!(!page(&b).contains("Could not be read"), "{block:?}");
        assert_eq!(html.matches(r#"for="m-"#).count(), 4, "{block:?}");
        // Behind a share link: that it is missing, never why.
        let shared = shared_page(&without(&b, block));
        assert!(!shared.contains(why), "{block:?}: {shared}");
        if block != BoardBlock::TopErrors {
            assert!(shared.contains("Could not be read now."), "{block:?}");
        }
        for html in [&html, &shared] {
            assert!(!html.contains("secret_9"), "{block:?}: {html}");
        }
    }
    // The share of the app OpenLens sees is behind the ⓘ of the title.
    let html = page(&without(&b, BoardBlock::CaptureCoverage));
    let about = between(&html, r#"id="page-about""#, "</span>");
    assert!(about.contains("could not be read now"), "{about}");
}

/// Of a tile only its number is missing: the three others keep theirs.
#[test]
fn the_other_tiles_keep_their_number() {
    let b = explained();
    for (block, key) in [
        (BoardBlock::Performance, "performance"),
        (BoardBlock::Churn, "churn"),
    ] {
        let html = page(&without(&b, block));
        for k in ["people", "churn", "errors", "performance"] {
            let tile = between(&html, &format!(r#"for="m-{k}""#), "</label>");
            assert_eq!(tile.contains("Could not be read"), k == key, "{k}: {tile}");
        }
    }
}

/// While there is no period before: no "before" and no arrow, one line says
/// from which day changes show, and the churn from which day it is known.
#[test]
fn the_first_days_compare_with_nothing_and_say_until_when() {
    let mut b = explained();
    b.features = vec![super::features_tests::used("export", 40, 10)];
    b.movement = None;
    if let Some(p) = b.performance.as_mut() {
        p.before = None;
    }
    if let Some(c) = b.curves.as_mut() {
        let of_the_period = c.series.len() - c.days;
        c.series.drain(..of_the_period);
    }
    b.churn = Some(ChurnLine {
        window: 14,
        daily: Some(Daily {
            state: State::TooYoung,
            first_day: Some("2026-12-07".into()),
            ..Daily::default()
        }),
        ..ChurnLine::default()
    });
    b.window = Some(BoardWindow {
        release: None,
        since: "2026-11-09 00:00".into(),
        until: Some("2026-11-19 00:00".into()),
        days: 10,
        label: "Since 2026-11-09".into(),
        compares_from: Some("2027-01-04".into()),
        previous: None,
        ..b.window.unwrap()
    });
    let html = page(&b);
    assert!(
        html.contains(&format!("Changes show from {}", states::day("2027-01-04"))),
        "{html}"
    );
    // The period is said with a day that people read.
    let since = format!("Since {}", states::day("2026-11-09"));
    assert!(
        html.contains(&since) && !html.contains("Since 2026"),
        "{html}"
    );
    let tiles = between(&html, r#"class="mtiles""#, "<section");
    assert!(!tiles.contains("before"), "{tiles}");
    assert!(
        tiles.contains(&format!("From {}", states::day("2026-12-07"))),
        "{tiles}"
    );
    let churn = between(&html, r#"id="p-churn""#, "</section>");
    assert!(churn.contains("it needs 28 days after the first visits"));
    let used = between(&html, r#"id="use-h""#, "</section>");
    assert!(!used.contains("before") && !used.contains("trend-arrow"));
    // Old enough: no such line.
    assert!(!page(&explained()).contains("Changes show from"));
}

/// Without a feature map the card says what one is, and gives the prompt of
/// the setup page to copy: readable without a script. The features the app
/// names by itself stay listed.
#[test]
fn without_a_map_the_card_gives_the_prompt() {
    let b = Board {
        map_version: None,
        features: vec![openlens_engine::FeatureUse {
            declared: false,
            ..super::features_tests::used("export", 40, 10)
        }],
        ..full()
    };
    let html = page(&b);
    let card = between(&html, r#"id="use-h""#, "</section>");
    let prompt = crate::setup_progress::map_prompt("P", "p1");
    let text = between(card, r#"id="map-prompt""#, "</pre>");
    assert!(text.contains(&prompt), "{text}");
    assert!(card.contains(r#"aria-controls="map-prompt""#), "{card}");
    assert_eq!(card.matches(r#"class="fline""#).count(), 1, "{card}");
    // A reader of a share link has no agent to ask.
    let shared = shared_page(&b);
    assert!(!shared.contains("map-prompt"), "{shared}");
    assert!(shared.contains("no list of its features yet"), "{shared}");
    assert!(!page(&full()).contains("map-prompt"));
}
