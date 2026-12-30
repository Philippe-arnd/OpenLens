//! The list of surveys: the marks, who is asked, the switch.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::list_cells::Days;

fn listed(key: &str, question: &str, kind: &str) -> Listed {
    Listed {
        survey: Survey {
            key: key.into(),
            question: question.into(),
            kind: kind.into(),
            choices: Vec::new(),
            trigger: "order_paid".into(),
            enabled: true,
            sample: 10,
            roles: Vec::new(),
            target: None,
        },
        feature: None,
    }
}

fn rated(key: &str, marks: [i64; 5]) -> SurveyResults {
    let answered: i64 = marks.iter().sum();
    let total: i64 = marks.iter().zip(1..).map(|(n, m)| n * m).sum();
    SurveyResults {
        key: key.into(),
        marks: marks
            .iter()
            .zip(1..)
            .map(|(n, m)| (m.to_string(), *n))
            .collect(),
        answered,
        mean: Some(total as f64 / answered as f64),
        ..SurveyResults::default()
    }
}

fn page(
    list: &[Listed],
    results: Result<&[SurveyResults], &str>,
    (admin, may_change, texts): (bool, bool, bool),
) -> String {
    let view = SurveysView {
        surveys: list,
        results,
        days: &Days {
            from: "2026-12-01".into(),
            to: "2026-12-28".into(),
            today: None,
        },
        texts,
        map: None,
        sizes: &BTreeMap::new(),
        admin,
        may_change,
    };
    let p = ProjectInfo {
        id: "app",
        name: "App",
        key: "k",
    };
    surveys(&p, &view).into_string()
}

const ALL: (bool, bool, bool) = (true, true, true);

#[test]
fn a_mean_has_its_answers_beside_it_and_its_bars_have_their_numbers() {
    let list = [listed("pay", "How easy was it to pay?", "rating")];
    let html = page(&list, Ok(&[rated("pay", [1, 0, 2, 3, 4])]), ALL);
    assert!(
        html.contains("3.9") && html.contains("10 answers"),
        "{html}"
    );
    assert!(html.contains("1: 1 answer, 2: 0 answers, 3: 2 answers, 4: 3 answers, 5: 4 answers"));
    let marks = html.split("class=\"marks ").nth(1).unwrap();
    let marks = marks.split("</svg>").next().unwrap();
    assert_eq!(marks.matches("<text").count(), 5, "each mark has its name");
    assert!(html.contains("After order_paid, 1 person in 10"));
    assert!(!html.contains("has the lowest mark"), "one mean only");
}

#[test]
fn the_lowest_mean_is_named_only_against_another_one() {
    let list = [
        listed("pay", "Easy to pay?", "rating"),
        listed("find", "Easy to find?", "rating"),
    ];
    let two = [
        rated("pay", [0, 0, 0, 0, 4]),
        rated("find", [0, 2, 1, 0, 0]),
    ];
    let html = page(&list, Ok(&two), ALL);
    let said = "“Easy to find?”</strong> has the lowest mark: 2.3 of 5, from 3 answers.";
    assert!(html.contains(said), "{html}");
    let same = [
        rated("pay", [0, 0, 0, 0, 4]),
        rated("find", [0, 0, 0, 0, 1]),
    ];
    assert!(!page(&list, Ok(&same), ALL).contains("has the lowest mark"));
}

#[test]
fn a_choice_shows_the_answer_given_most_and_its_share() {
    let r = SurveyResults {
        key: "found".into(),
        marks: vec![("yes".into(), 3), ("no".into(), 1)],
        answered: 4,
        ..SurveyResults::default()
    };
    let html = page(&[listed("found", "Found it?", "yes_no")], Ok(&[r]), ALL);
    assert!(html.contains("<strong>Yes</strong> 75"), "{html}");
}

#[test]
fn texts_lead_to_the_feedback_only_for_who_reads_them() {
    let list = [listed("miss", "What do you miss?", "text")];
    let mut r = SurveyResults {
        key: "miss".into(),
        answered: 17,
        texts: 17,
        ..SurveyResults::default()
    };
    let html = page(&list, Ok(&[r.clone()]), (false, false, false));
    assert!(html.contains("17 texts, only admins read them."), "{html}");
    assert!(!html.contains("Read them in Feedback"));
    r.latest_text = vec!["<b>dark mode</b>".into()];
    let html = page(&list, Ok(&[r]), ALL);
    assert!(html.contains("17 texts") && html.contains("Read them in Feedback"));
    assert!(html.contains("&lt;b&gt;dark mode"), "escaped");
}

#[test]
fn only_an_admin_gets_the_switch_of_a_follow_up_question_that_is_off() {
    let mut x = listed("why", "Why?", "text");
    x.survey.enabled = false;
    x.survey.target = Some(openlens_flags::survey::Target {
        cohort: "churned".into(),
        feature: None,
        step: None,
        idle_days: None,
        min_drop: None,
    });
    let list = [x, listed("pay", "Easy to pay?", "rating")];
    let switches = |who| page(&list, Ok(&[]), who).matches("role=\"switch\"").count();
    assert_eq!(switches((true, true, true)), 2);
    assert_eq!(switches((false, true, false)), 1);
    assert_eq!(switches((false, false, false)), 0);
}

#[test]
fn answers_not_read_are_not_none() {
    let list = [listed("pay", "Easy to pay?", "rating")];
    let html = page(&list, Err("too slow"), ALL);
    assert!(html.contains("The answers could not be read now: too slow"));
    assert!(html.contains("Not read") && !html.contains("0 answers"));
    assert!(html.contains("role=\"switch\""), "the switch still works");
}
