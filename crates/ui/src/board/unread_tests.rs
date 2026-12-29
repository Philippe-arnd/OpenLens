//! A board that lacks a block says which, and never that there is nothing
//! (#1206, D-269).

use openlens_engine::commands::in_flight::Running;
use openlens_engine::{UnreadBlock, UnreadReason};

use super::tests::{full, page, shared_page};
use super::*;

/// What the board says of a block that was read and holds nothing.
const NOTHING: [&str; 4] = [
    "no measurement in the last 7 days",
    "nobody was active",
    "No daily curve for this board yet",
    "No session carried it",
];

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
