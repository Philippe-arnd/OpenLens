//! Feedback themes that cannot be read are said, never taken for none
//! (#1277): a pass that believed it would group every text again.

use openlens_engine::commands::feedback::{List, ListInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::feedback_themes;

use crate::maintenance::TestHost;

#[tokio::test]
async fn themes_that_cannot_be_read_are_not_an_empty_list() {
    let (h, p) = TestHost::new();
    feedback_themes::set(h.meta(), &p.id, true).unwrap();
    assert_eq!(feedback_themes::switched(h.meta(), &p.id), Ok(true));
    let list = async |detail: bool| {
        let input = ListInput {
            project: p.id.clone(),
            ..ListInput::default()
        };
        let caller = Caller {
            detail,
            ..Caller::default()
        };
        List::run(&h, &caller, input).await.unwrap()
    };
    assert!(!list(true).await.themes_unread);

    h.meta().lose_table_for_tests("settings").unwrap();
    assert!(feedback_themes::read(h.meta(), &p.id).is_err());
    assert!(feedback_themes::switched(h.meta(), &p.id).is_err());
    assert!(!feedback_themes::is_on(h.meta(), &p.id), "nothing is sent");
    let r = list(true).await;
    assert!(r.themes_unread, "the feedback itself is still read");
    // Who may not read the texts is told nothing of the themes.
    assert!(!list(false).await.themes_unread);
}
