//! What Home says of what could not be read (#1206, D-269).

use openlens_engine::UnreadReason;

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
