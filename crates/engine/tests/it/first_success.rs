//! The way to a first success (#1440), as `explore.flows` gives it.

use openlens_engine::commands::explore::{FlowReport, Flows, FlowsInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::rollups::day_features;
use openlens_event::daily_id;
use openlens_featuremap::FeatureMap;
use openlens_query::Reads;
use openlens_storage::rollup;

use super::maintenance::TestHost;
use super::page_map::{at, store};
use super::*;

fn map() -> FeatureMap {
    parse(
        "features:\n  - key: search\n    name: Search\n    success: found\n\
         \x20 - key: write\n    name: Write\n    success: entry_saved\n",
    )
    .map
    .unwrap()
}

/// `who` uses the feature `first`, finds something, then writes an entry:
/// two first successes in one session, `days` days ago.
fn two_successes(project: &str, days: i64, who: &str, first: &str) -> Vec<Event> {
    let event = |minute, name: &str, feature: Option<&str>| {
        let mut e = at(project, days, minute, who, name, "{}".into());
        e.feature = feature.map(Into::into);
        e
    };
    vec![
        event(0, "$click", Some(first)),
        event(1, "found", None),
        event(2, "$click", Some("write")),
        event(3, "entry_saved", None),
    ]
}

async fn flows(h: &TestHost, project: &str) -> FlowReport {
    let input = FlowsInput {
        project: project.into(),
        ..FlowsInput::default()
    };
    Flows::run(h, &Caller::default(), input).await.unwrap()
}

/// Four people who search, then one who exports first.
fn five_people(h: &TestHost, project: &str) {
    let mut all = Vec::new();
    for who in ["ann", "bob", "cat", "dan"] {
        all.extend(two_successes(project, 10, who, "search"));
    }
    all.extend(two_successes(project, 10, "eve", "export"));
    store(h, &all);
}

#[tokio::test]
async fn somebody_with_two_first_successes_counts_once() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    five_people(&h, &p.id);
    let got = flows(&h, &p.id).await;
    assert_eq!(got.flow.sessions, 5);
    let first = got.first_success.unwrap();
    assert_eq!((first.days, first.reached), (90, 5));
    // What came after the first success is not on the way to it.
    let features: Vec<_> = first.features.iter().map(|x| x.feature.as_str()).collect();
    assert_eq!(features, ["search"]);
    assert_eq!(first.paths.len(), 1, "{first:?}");
    let way = &first.paths[0];
    assert_eq!((way.features.join(" "), way.people), ("search".into(), 4));
    assert!((way.share - 0.8).abs() < 1e-9, "{way:?}");
    // One person alone came through the export.
    assert!(first.left_out, "{first:?}");
}

/// Ninety days read event by event would be the whole app: the days that are
/// over come from their daily tables.
#[tokio::test]
async fn the_way_to_a_success_reads_closed_days_from_the_daily_tables() {
    let (mut h, p) = TestHost::new();
    let map = map();
    h.set_map(map.clone());
    five_people(&h, &p.id);
    h.roll_up(&p.id, &day_features(Some((&map, 1)))).await;
    let reads = Reads::default();
    h.note_reads(&reads);
    let first = flows(&h, &p.id).await.first_success.unwrap();
    assert_eq!((first.reached, first.paths[0].people), (5, 4));
    let last = rollup::last_closed(Utc::now()).to_string();
    let mut mine = reads.take();
    mine.retain(|r| r.sql.contains("WITH firsts AS"));
    assert_eq!(mine.len(), 2, "the features, and the paths");
    for r in mine {
        let closed: Vec<_> = r.event_days.iter().filter(|d| **d <= last).collect();
        assert!(closed.is_empty(), "{closed:?}: {}", r.sql);
    }
}

#[tokio::test]
async fn a_way_that_cannot_be_read_leaves_the_flow() {
    let (mut h, p) = TestHost::new();
    h.set_map(map());
    five_people(&h, &p.id);
    h.fail_queries(&["WITH firsts AS"]);
    let got = flows(&h, &p.id).await;
    assert_eq!(got.flow.sessions, 5);
    assert!(got.first_success.is_none());
    let why = got.first_success_note.unwrap();
    assert!(why.contains("could not be read"), "{why}");
}

/// Somebody anonymous is followed for a day, and has another id the next
/// one: the people are those of an average day (D-322).
#[tokio::test]
async fn anonymous_users_are_followed_for_one_day() {
    let (mut h, p) = TestHost::new();
    h.set_map(map());
    let mut all = Vec::new();
    for day in [1, 2] {
        for n in 0..9 {
            let id = format!("{}{:020x}", daily_id::USER, 100 * day + n);
            all.extend(two_successes(&p.id, day, &id, "search"));
        }
    }
    store(&h, &all);
    let who = super::anonymous_users::identity(h.data_dir(), &p.id, &all).await;
    h.set_identity(who);
    let first = flows(&h, &p.id).await.first_success.unwrap();
    assert!((3..=9).contains(&first.reached), "{first:?}");
    assert_eq!(first.paths[0].people, first.reached);
    assert!((first.paths[0].share - 1.0).abs() < 1e-9, "{first:?}");
}
