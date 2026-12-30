//! The page of one recommendation (#1331).

#![allow(clippy::unwrap_used)]

use openlens_engine::commands::actions::{One, Outcome, Past};

use super::super::tests::waiting;
use super::*;

const P: ProjectInfo<'static> = ProjectInfo {
    id: "p1",
    name: "App",
    key: "",
};

fn decided(issue: &str) -> Past {
    Past {
        id: "a1".into(),
        title: "Fix 1".into(),
        proposed_title: None,
        decision: "approved",
        day: "2026-12-02".into(),
        state: Outcome::UnderWay,
        reason: None,
        issue: Some(issue.into()),
        release: None,
        shipped: None,
        measure: None,
        conclusion: None,
    }
}

fn of(state: State, past: Vec<Past>) -> One {
    let mut action = waiting("a1", "Fix 1").action;
    action.state = state;
    One {
        action: Some(action),
        predictions: Vec::new(),
        judged: Vec::new(),
        past,
        can_predict: state == State::Approved,
        stands: None,
        unavailable: Vec::new(),
    }
}

fn page(v: &One, at: &RecommendationAt, admin: bool) -> String {
    render(recommendation(&P, "a1", v, &Curves::default(), at, admin))
}

#[test]
fn an_address_opens_over_https_only() {
    let at = RecommendationAt::default();
    let html = page(
        &of(State::Approved, vec![decided("https://git.example/i/1")]),
        &at,
        true,
    );
    let link = "href=\"https://git.example/i/1\" rel=\"noopener noreferrer\"";
    assert!(html.contains(link), "{html}");
    let html = page(
        &of(State::Approved, vec![decided("javascript:alert(1)")]),
        &at,
        true,
    );
    assert!(!html.contains("href=\"javascript"), "{html}");
}

#[test]
fn each_state_has_its_forms_and_a_reader_none() {
    let at = RecommendationAt::default();
    let ways = |state, admin| {
        let html = page(&of(state, Vec::new()), &at, admin);
        ["approve", "dismiss", "ask", "record", "predict"]
            .into_iter()
            .filter(|w| html.contains(&format!("action=\"/p/p1/actions/a1/{w}\"")))
            .collect::<Vec<_>>()
    };
    assert_eq!(ways(State::New, true), ["approve", "dismiss", "ask"]);
    assert_eq!(ways(State::Approved, true), ["record", "predict"]);
    assert_eq!(ways(State::Shipped, true), [""; 0]);
    assert_eq!(ways(State::New, false), [""; 0]);
    assert_eq!(ways(State::Approved, false), [""; 0]);
}

#[test]
fn what_left_the_list_shows_what_was_kept() {
    let mut v = of(State::Approved, vec![decided("https://git.example/i/1")]);
    v.action = None;
    v.can_predict = false;
    v.stands = Some("It is in a release.".into());
    let html = page(&v, &RecommendationAt::default(), true);
    assert!(html.contains("Its finding is closed"), "{html}");
    assert!(html.contains("Approved on"), "{html}");
    assert!(html.contains("It is in a release."), "{html}");
}
