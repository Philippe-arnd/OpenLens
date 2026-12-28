//! Who counts as a user, on every surface (#1170, D-150, D-191): an
//! identified person; every visitor while nobody outside the team was
//! identified; never the team nor `$server`.

use openlens_engine::{Filters, board};
use openlens_event::Event;

use super::lifecycle::{ev, store};

/// What `openlens-cli verify` sends to check the linkage (#711): a visit
/// and an `$identify` of a test person of the team, in `development`.
fn verify_run() -> Vec<Event> {
    let mut page = ev("verify-anon", "$pageview", "s-verify", 6, "/", "{}");
    let mut who = ev(
        "verify-person",
        "$identify",
        "s-verify",
        5,
        "/",
        r#"{"$anon_distinct_id":"verify-anon","$internal":true}"#,
    );
    page.environment = "development".into();
    who.environment = "development".into();
    vec![page, who]
}

/// #1163: an app without login keeps its visitors as users after
/// `openlens-cli verify` (or any team member) was identified; the first
/// identified person outside the team ends that.
#[tokio::test]
async fn a_team_member_does_not_end_the_count_of_visitors_as_users() {
    let mut evs: Vec<Event> = (0..5)
        .map(|i| {
            ev(
                &format!("anon-{i}"),
                "$pageview",
                &format!("s-{i}"),
                30,
                "/",
                "{}",
            )
        })
        .collect();
    let users = |evs: Vec<Event>| async move {
        let (_dir, q) = store(&evs);
        let b = board(&q, "p", &Filters::default(), None).await.unwrap();
        (b.users.mau, b.users.known, b.users.anonymous)
    };
    let before = users(evs.clone()).await;
    assert_eq!(before, (5, 5, 0), "nobody identified: visitors are users");
    evs.extend(verify_run());
    assert_eq!(users(evs.clone()).await, before, "the team ends nothing");
    evs.push(ev("alice", "$identify", "s-alice", 20, "/", "{}"));
    assert_eq!(
        users(evs).await,
        (1, 1, 5),
        "one identified person: only identified people are users"
    );
}
