//! The cards of Next actions (#1329).

#![allow(clippy::unwrap_used)]

use openlens_engine::card_curves::{CardCurve, Point};
use openlens_engine::commands::actions::{Case, Tracked};

use super::*;

const P: ProjectInfo<'static> = ProjectInfo {
    id: "p1",
    name: "App",
    key: "",
};

pub(super) fn waiting(id: &str, title: &str) -> Decision {
    let t: Tracked = serde_json::from_value(serde_json::json!({
        "id": id, "since": "2026-12-01",
        "finding": {"kind": "error", "subject": "x", "title": title,
            "evidence": ["Nine people met it.", "9 users"],
            "links": ["/p/p1/errors"], "priority": "high"},
    }))
    .unwrap();
    Decision {
        action: Action {
            id: t.id,
            state: State::New,
            mark: format!("mark-{id}"),
            finding: t.finding,
            current: true,
            proposed: None,
            proposed_title: None,
            work: None,
            expected: None,
            removes: None,
            case: Case::default(),
            asked: None,
            draft: None,
            ticket: None,
            dismissed: None,
            last_decision: None,
            unkept: None,
        },
        predictions: Vec::new(),
    }
}

fn inbox(n: usize, more: usize) -> Inbox {
    Inbox {
        waiting: (1..=n)
            .map(|i| waiting(&format!("a{i}"), &format!("Fix {i}")))
            .collect(),
        more,
        ..Inbox::default()
    }
}

fn page(v: &Inbox, curves: &Curves, at: &ActionsAt, admin: bool) -> String {
    render(next_actions(&P, v, curves, at, admin, &html! {}))
}

fn plain(v: &Inbox, admin: bool) -> String {
    page(v, &Curves::default(), &ActionsAt::default(), admin)
}

/// The card of `id`, from its element to its end.
fn card<'a>(html: &'a str, id: &str) -> &'a str {
    let at = html.find(&format!("id=\"card-{id}\"")).unwrap();
    let rest = &html[html[..at].rfind("<article").unwrap()..];
    &rest[..rest.find("</article>").unwrap()]
}

#[test]
fn a_card_closes_with_three_plain_forms() {
    let html = plain(&inbox(2, 0), true);
    for id in ["a1", "a2"] {
        let c = card(&html, id);
        for way in ["approve", "ask", "dismiss"] {
            let action = format!("action=\"/p/p1/actions/{id}/{way}\"");
            assert!(c.contains(&action), "{way}: {c}");
        }
        let marks = c
            .matches(&format!("name=\"seen\" value=\"mark-{id}\""))
            .count();
        assert_eq!(marks, c.matches("<form").count(), "each says what was read");
    }
    let reader = plain(&inbox(2, 0), false);
    assert!(!reader.contains("<form method=\"post\" action=\"/p/p1/actions"));
    assert!(reader.contains("Later"), "a reader moves between them");
}

#[test]
fn the_links_lead_from_a_card_to_the_next_and_round() {
    for (n, more) in [(2, 0), (5, 0), (5, 2)] {
        let html = plain(&inbox(n, more), true);
        for i in 1..=n {
            let c = card(&html, &format!("a{i}"));
            assert!(c.contains(&format!("{i} of {n}")), "{c}");
            assert_eq!(c.matches("aria-current=\"true\"").count(), 1);
            assert!(c.contains(&format!(
                "href=\"#card-a{i}\" aria-label=\"Fix {i}\" title=\"Fix {i}\" aria-current"
            )));
            let next = i % n + 1;
            let prev = (i + n - 2) % n + 1;
            assert!(c.contains(&format!("href=\"#card-a{next}\" data-go=\"next\"")));
            assert!(c.contains(&format!("href=\"#card-a{prev}\" data-go=\"prev\"")));
            let later = &c[c.find("nc-foot").unwrap()..];
            assert!(
                later.contains(&format!("href=\"#card-a{next}\"")),
                "{later}"
            );
        }
        assert_eq!(html.contains("2 more: they show as you decide."), more == 2);
        assert_eq!(html.matches("class=\"ncard card on\"").count(), 1);
    }
    let one = plain(&inbox(1, 0), true);
    assert!(card(&one, "a1").contains("1 of 1"));
    for gone in ["data-go", "Later", "aria-current=\"true\""] {
        assert!(!card(&one, "a1").contains(gone), "{gone}");
    }
}

#[test]
fn a_refused_decision_opens_its_card_with_what_was_typed() {
    let at = ActionsAt {
        card: Some("a2".into()),
        refused: Some("Not asked. It changed.".into()),
        note: "Which <browsers>?".into(),
        ..ActionsAt::default()
    };
    let html = page(&inbox(3, 0), &Curves::default(), &at, true);
    let c = card(&html, "a2");
    assert!(c.contains("class=\"ncard card on\""), "{c}");
    assert!(c.contains("Not asked. It changed.") && c.contains("role=\"alert\""));
    assert!(c.contains("value=\"Which &lt;browsers&gt;?\""), "{c}");
    assert!(c.contains("<details class=\"nc-open\" open>"), "{c}");
    assert_eq!(html.matches("Not asked.").count(), 1);
    assert_eq!(html.matches("class=\"ncard card on\"").count(), 1);
    // About one that is not on the list any more.
    let at = ActionsAt {
        card: Some("gone".into()),
        ..at
    };
    let html = page(&inbox(3, 0), &Curves::default(), &at, true);
    assert_eq!(html.matches("Not asked.").count(), 1);
    assert!(card(&html, "a1").contains("class=\"ncard card on\""));
}

#[test]
fn a_card_without_a_proposal_says_what_was_found_and_no_empty_line() {
    let html = plain(&inbox(1, 0), true);
    let c = card(&html, "a1");
    assert!(c.contains("Fix 1</h2>") && c.contains("Nine people met it."));
    assert!(c.contains("No recommendation yet"));
    assert!(!c.contains("Work") && !c.contains("Expects"), "{c}");
}

#[test]
fn a_proposal_asks_its_question_and_its_words_are_data() {
    let mut v = inbox(1, 0);
    let a = &mut v.waiting[0].action;
    a.proposed_title = Some("Repair <b>Continue</b>?".into());
    a.proposed = Some(("2026-12-20".into(), "Wait for the address".into()));
    a.work = Some("Half a day".into());
    a.case.recommendation = Some("<b>Ship</b> it".into());
    a.expected = Some(openlens_engine::commands::actions::Expected {
        metric: "error_rate".into(),
        value: 0.03,
        by: "2099-01-10".into(),
    });
    let html = plain(&v, true);
    let c = card(&html, "a1");
    assert!(
        c.contains("Repair &lt;b&gt;Continue&lt;/b&gt;?</h2>"),
        "{c}"
    );
    assert!(c.contains("class=\"nc-line\">Fix 1<"), "{c}");
    assert!(c.contains("Half a day"), "{c}");
    assert!(c.contains("3% or less, by 10 January 2099."), "{c}");
    assert!(c.contains("&lt;b&gt;Ship"), "{c}");
}

/// The curve fails alone: the card and its buttons stay.
#[test]
fn a_curve_that_cannot_be_read_leaves_the_card() {
    let v = inbox(2, 0);
    let day = |i: usize| Point {
        day: format!("2026-12-{:02}", i + 1),
        value: Some(i as f64),
    };
    let curve = CardCurve {
        label: "Users a day".into(),
        share: false,
        days: (0..28).map(day).collect(),
        previous: Vec::new(),
    };
    let mut curves = Curves::default();
    curves.of.insert("a1".into(), Err("busy".into()));
    curves.of.insert("a2".into(), Ok(Some(curve)));
    let html = page(&v, &curves, &ActionsAt::default(), true);
    let broken = card(&html, "a1");
    assert!(broken.contains("The curve could not be read now."));
    assert!(broken.contains("Approve"), "{broken}");
    assert!(card(&html, "a2").contains("class=\"mchart"));
}

#[test]
fn an_empty_page_never_says_that_all_is_well() {
    let html = plain(&Inbox::default(), true);
    assert!(html.contains("Nothing left to decide"), "{html}");
    assert!(html.contains("Not analysed yet"), "{html}");
    assert!(html.contains("Connect your agent"), "{html}");
    assert!(html.contains("That does not say that all is well"));
    assert!(!html.contains(crate::cards_tag()));
    assert!(plain(&inbox(1, 0), true).contains(crate::cards_tag()));
}
