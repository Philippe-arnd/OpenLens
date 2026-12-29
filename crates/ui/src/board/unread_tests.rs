//! A board that lacks a block says which, and never that there is nothing
//! (#1206, D-269).

use openlens_engine::commands::in_flight::Running;
use openlens_engine::{UnreadBlock, UnreadReason};

use super::tests::{between, full, page, shared_page};
use super::*;

/// What the board says of a block that was read and holds nothing.
const NOTHING: [&str; 4] = [
    "no measurement in the last 7 days",
    "nobody was active",
    "No daily curve for this board yet",
    "No session carried it",
];

/// The tile labelled `label` among the outcomes, or nothing.
fn tile<'a>(html: &'a str, label: &str) -> Option<&'a str> {
    let tiles = between(html, r#"id="out-h""#, "</section>");
    let mut slots = tiles.split(r#"class="kpi-slot""#).skip(1);
    slots.find(|t| t.contains(&format!("Definition: {label}\"")))
}

/// D-281: the revenue and the active accounts are read beside the board.
/// One that could not be read has its tile, which says so, as the note
/// does: a missing tile says that the app has none.
#[test]
fn revenue_or_accounts_that_could_not_be_read_have_a_tile_that_says_so() {
    let b = Board {
        accounts: None,
        ..full()
    };
    let html = page(&b);
    assert!(tile(&html, "Active accounts").is_none() && tile(&html, "Revenue").is_none());
    let failed = Board {
        unread_beside: openlens_engine::UnreadBeside {
            revenue: true,
            accounts: true,
        },
        ..b.clone()
    };
    let html = page(&failed);
    for label in ["Active accounts", "Revenue"] {
        let tile = tile(&html, label).unwrap();
        assert!(tile.contains("could not be read now"), "{label}: {tile}");
    }
    // The churn rate keeps its place: it was read.
    let churn = tile(&html, "Churn rate").unwrap();
    assert!(!churn.contains("could not be read now"), "{churn}");
    let note = between(&html, "Could not be read now: ", "</p>");
    assert!(
        note.contains("active accounts (") && note.contains("revenue ("),
        "{note}"
    );
    // A share link shows neither, and does not say that there is one.
    assert_eq!(shared_page(&failed), shared_page(&b));
}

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

/// A board with nothing in the blocks of [`NOTHING`].
fn quiet() -> Board {
    let mut b = Board {
        vitals: Vec::new(),
        churn: None,
        accounts: None,
        curves: None,
        ..full()
    };
    b.in_flight.flags = vec![Running {
        key: "beta".into(),
        rollout: 50,
        cohort: None,
    }];
    b
}

#[test]
fn a_missing_block_is_named_with_its_reason_and_never_looks_empty() {
    let b = quiet();
    let html = page(&b);
    for nothing in NOTHING {
        assert!(html.contains(nothing), "{nothing}: {html}");
    }
    assert!(!html.contains("ould not be read now"), "{html}");

    let missing = [
        (BoardBlock::Vitals, UnreadReason::TimeLimit),
        (BoardBlock::Churn, UnreadReason::Memory),
        (BoardBlock::Curves, UnreadReason::Memory),
        (BoardBlock::FlagCohorts, UnreadReason::Error),
        (BoardBlock::Server, UnreadReason::Error),
    ];
    let b = Board {
        server: None,
        unread: missing
            .map(|(block, reason)| UnreadBlock {
                block,
                reason,
                error: "query 12 of /srv/data".into(),
            })
            .to_vec(),
        ..b
    };
    let (html, link) = (page(&b), shared_page(&b));
    for page in [&html, &link] {
        for nothing in NOTHING {
            assert!(!page.contains(nothing), "{nothing}: {page}");
        }
        for (block, _) in missing {
            assert!(page.contains(super::block_name(block)), "{block:?}: {page}");
        }
        assert!(page.contains("The daily curves could not be read now"));
        assert!(page.contains("The server requests could not be read now"));
        assert!(!page.contains("/srv/data"), "the error is for the log");
    }
    // Why: for the people of the project, not behind a share link.
    for reason in missing.map(|(_, r)| r.words()) {
        assert!(html.contains(reason), "{reason}: {html}");
        assert!(!link.contains(reason), "{reason}: {link}");
    }
}
