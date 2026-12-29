//! The hourly pass over the tickets (D-211, D-278): the release that shipped
//! an issue is the first one seen once it was closed, however many went out
//! since.

use openlens_engine::commands::Host;
use openlens_engine::commands::tickets::{self, Ticket};

use super::*;
use crate::maintenance::TestHost;

/// Closed `closed` days ago in a tracker OpenLens does not read, on a
/// project where a release went out on each of the days `released`.
async fn followed(closed: i64, released: std::ops::RangeInclusive<i64>) -> Ticket {
    let (h, p) = TestHost::new();
    let day = |ago: i64| (Utc::now() - Duration::days(ago)).format("%Y-%m-%d");
    let ticket = serde_json::json!([{
        "fp": "t1", "kind": "error", "subject": "s", "title": "Fewer errors",
        "created": day(closed).to_string(), "closed": day(closed).to_string(),
        "issue": [0, "https://tracker.example/browse/APP-7"], "recorded": true,
    }]);
    h.meta()
        .set_project_setting(&p.id, "tickets", &ticket.to_string())
        .unwrap();
    let visits: Vec<Event> = released
        .enumerate()
        .map(|(n, ago)| {
            let release = format!("v{ago}");
            let visit = E {
                user: "ann",
                role: "member",
                session: "s1",
                event: "$pageview",
                mins_ago: ago * 24 * 60,
                feature: None,
                release: &release,
                props: "{}",
            };
            let mut e = mk(&visit, n);
            e.project.clone_from(&p.id);
            e
        })
        .collect();
    let (mut w, _) = Writer::open(h.data_dir(), FlushPolicy::default()).unwrap();
    w.append(&visits).unwrap();
    w.flush().unwrap();
    tickets::hourly(&h, &p).await;
    tickets::load(h.meta(), &p.id).remove(0)
}

#[tokio::test]
async fn an_issue_shipped_in_the_first_release_after_it_and_not_a_later_one() {
    // One release a day for 20 days, and the closing day recorded late.
    let t = followed(15, 0..=20).await;
    let shipped = t.shipped_in.unwrap();
    assert!(shipped.starts_with("v15|"), "{shipped}");
}

#[tokio::test]
async fn a_release_already_there_when_the_window_starts_ships_nothing() {
    let first = openlens_engine::releases::WINDOW_DAYS - 1;
    let t = followed(first + 5, first..=first).await;
    assert!(t.shipped_in.is_none(), "it may be older than the issue");
}
