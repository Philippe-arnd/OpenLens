//! The list of the recorded sessions: its lines, and what its links keep.
#![allow(clippy::unwrap_used)]

use super::*;
use openlens_engine::commands::replays::{Counts, Mark};
use openlens_engine::session_digest::Kind;
use openlens_engine::session_digest::story::Tally;

fn rec(session: &str, secs: i64, marks: &[(i64, bool)]) -> Recording {
    let errors = marks.iter().filter(|m| m.1).count();
    Recording {
        session: session.into(),
        person: "ann".into(),
        started: chrono::Utc::now(),
        secs,
        browser: Some("Firefox".into()),
        read: true,
        tally: Some(Tally {
            errors,
            frictions: marks.len() - errors,
        }),
        moments: marks
            .iter()
            .map(|(ms, error)| Mark {
                ms: *ms,
                kind: if *error { Kind::Error } else { Kind::DeadClick },
                error: *error,
            })
            .collect(),
        used: Vec::new(),
        replay: String::new(),
    }
}

fn listed(recordings: Vec<Recording>) -> Replays {
    Replays {
        days: 28,
        show: Show::Troubled,
        counts: Counts {
            all: 9,
            troubled: 4,
            errors: 2,
        },
        unread: 0,
        recordings,
        next: None,
        missing: Vec::new(),
    }
}

fn page(read: &Replays, who: Option<&str>, view: View) -> String {
    let p = ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    };
    let rate = openlens_engine::ReplayRate::everything();
    let v = ReplaysView {
        read,
        show: None,
        who,
        search: "",
        view,
        older: false,
        rate: &rate,
    };
    let f = Filters::default();
    replays(&p, &Board::default(), &f, &v).into_string()
}

#[test]
fn moments_that_touch_are_one_dot_and_the_sentence_counts_them_all() {
    let r = rec(
        "s1",
        358,
        &[(1_000, false), (1_500, true), (300_000, false)],
    );
    let html = drawing(&r, 358).into_string();
    assert!(
        html.contains("aria-label=\"5 min 58 s, 3 moments, 1 error\""),
        "{html}"
    );
    assert!(html.contains("5:58"));
    assert_eq!(html.matches("<circle").count(), 2, "{html}");
    // An error is larger, not only red.
    assert!(html.contains("class=\"err\"") && html.contains("r=\"5\"") && html.contains("r=\"3\""));
    let many: Vec<(i64, bool)> = (0..100).map(|i| (i * 1_000, false)).collect();
    let r = rec("s2", 100, &many);
    let html = drawing(&r, 100).into_string();
    assert!(html.matches("<circle").count() <= 40);
    assert!(html.contains("100 moments") && !html.contains("error"));
}

#[test]
fn a_shorter_session_has_a_shorter_line() {
    let half = drawing(&rec("s1", 50, &[]), 100).into_string();
    assert!(
        half.contains("x2=\"50.00%\"") && half.contains("0 moments"),
        "{half}"
    );
}

#[test]
fn not_read_yet_is_not_a_session_without_a_moment() {
    let mut new = rec("new", 60, &[]);
    (new.read, new.tally) = (false, None);
    let mut read = listed(vec![new]);
    read.unread = 1;
    let html = page(&read, None, View::default());
    assert!(html.contains("Not read yet") && html.contains("1 session is not read yet"));
    assert!(!html.contains("0 moments"), "{html}");
    let quiet = page(&listed(vec![rec("s", 60, &[])]), None, View::default());
    assert!(quiet.contains("1 min, 0 moments") && !quiet.contains("Not read yet"));
}

#[test]
fn the_end_is_told_only_of_what_can_be_finished() {
    let used = |name: &str, end| Used {
        feature: name.to_lowercase(),
        name: Some(name.into()),
        end,
    };
    let said = |all: Vec<Used>| {
        let mut r = rec("s", 60, &[]);
        r.used = all;
        ended(&r).into_string()
    };
    assert!(said(vec![used("Search", None)]).contains("Not known"));
    let done = used("Checkout", Some(End::Finished));
    let left = used("Reports", Some(End::NotFinished));
    assert_eq!(said(vec![done.clone()]), "Finished");
    assert_eq!(said(vec![left.clone()]), "Did not finish");
    assert_eq!(said(vec![done, left]), "Did not finish Reports");
    let late = used("Checkout", Some(End::FinishedAfterError));
    assert_eq!(said(vec![late]), "Finished after an error");
}

/// Picking a person, an order or a choice keeps the others.
#[test]
fn the_links_of_the_list_keep_its_order_and_its_limit() {
    let read = listed(vec![rec("s1", 60, &[])]);
    let view = View {
        by_active: true,
        min_active_secs: 300,
    };
    let html = page(&read, Some("a b"), view);
    let who = format!("u={}", url_enc("a b"));
    for part in [
        format!("/p/d/replays?{who}&amp;sort=active&amp;active=5&amp;show=errors"),
        "/p/d/replays?sort=active&amp;active=5".to_owned(),
        format!("/p/d/replays?{who}&amp;active=5"),
        format!("/p/d/replays?{who}&amp;sort=active"),
    ] {
        assert!(html.contains(&format!("href=\"{part}")), "{part}: {html}");
    }
    assert!(html.contains("Only a b") && html.contains("More than 5 min active"));
}

/// The order and the length by activity look at the latest recordings only.
#[test]
fn a_list_by_activity_says_that_it_is_made_of_the_latest() {
    let read = listed(vec![rec("s1", 60, &[])]);
    let said = format!("the {} latest recordings", openlens_replay::LIST_LIMIT);
    assert!(!page(&read, None, View::default()).contains(&said));
    for (sort, active) in [(Some("active"), None), (None, Some("5"))] {
        let html = page(&read, None, View::from_query(sort, active));
        assert!(html.contains(&said), "{html}");
    }
}

#[test]
fn the_rate_reason_names_the_budget_in_force() {
    let floor = openlens_engine::replay_rate::DAILY_BUDGET;
    let r = openlens_engine::ReplayRate {
        rate: 0.5,
        active_users: 10_000,
        day: "2026-11-26".into(),
        budget: floor * 3,
        sample_rate: 0.2,
    };
    let why = rate_reason(&r);
    assert!(why.contains(&r.budget.to_string()), "{why}");
    assert!(!why.contains(&format!("{floor} recordings")), "{why}");
}
