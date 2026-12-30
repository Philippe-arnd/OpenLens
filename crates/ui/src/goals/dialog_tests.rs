//! The dialog that sets or changes a goal (#1338).

#![allow(clippy::unwrap_used)]

use openlens_engine::goals::{Spread, standing};
use openlens_engine::ranges::Range;

use super::tests::{choice, page, page_with, range, row, with};
use super::*;

/// The dialog of a page: from its element to its end.
fn dialog(html: &str) -> &str {
    let from = html.find("<dialog class=\"action-dialog\" id=\"set-goal\"");
    let rest = &html[from.unwrap()..];
    &rest[..rest.find("</dialog>").unwrap()]
}

/// The option of `kpi` in the measure to pick.
fn option<'a>(html: &'a str, kpi: &str) -> &'a str {
    let rest = &html[html.find(&format!("<option value=\"{kpi}\"")).unwrap()..];
    &rest[..rest.find("</option>").unwrap()]
}

/// The script passes the same cases (`sdk/js/test/goal-reading.test.ts`).
#[test]
fn the_engine_says_of_each_case_what_the_script_says() {
    let cases: serde_json::Value = serde_json::from_str(include_str!("cases.json")).unwrap();
    let cases = cases.as_array().unwrap();
    assert!(cases.len() > 10);
    for c in cases {
        let of = |key: &str| c[key].as_f64();
        let spread = match (of("low"), of("high")) {
            (Some(low), Some(high)) => Spread::Range(Range { low, high }),
            _ if c["exact"] == true => Spread::Exact,
            _ => Spread::Unknown,
        };
        let said = standing(of("now"), spread, of("target").unwrap(), c["up"] == true);
        assert_eq!(said.key(), c["reading"].as_str().unwrap(), "{}", c["why"]);
    }
}

#[test]
fn the_dialog_is_filled_by_the_server() {
    let mut ev = with(vec![]);
    let mut reports = choice("success:reports", "Reports, finished");
    reports.behind.spread = range(0.62, 0.8);
    ev.choices = vec![reports, choice("avg_secs", "Average session")];
    let html = page(&ev, true);
    let d = dialog(&html);
    assert!(!d.contains(" open "), "closed until it is asked for: {d}");
    let first = option(d, "success:reports");
    for part in [
        "selected",
        "data-now=\"0.71\"",
        "data-low=\"0.62\"",
        "data-high=\"0.8\"",
        "data-offered=\"78.1\"",
        "data-step=\"1\"",
        "71% now. Its best release was v2.3, with 84%.",
    ] {
        assert!(first.contains(part), "{part}: {first}");
    }
    // No range: the script has nothing to colour the value with.
    let second = option(d, "avg_secs");
    assert!(!second.contains("data-low") && !second.contains("data-exact"));
    // Without a script, − and + do nothing, so they are not there.
    assert_eq!(d.matches("data-step-by").count(), 2);
    assert!(d.contains("aria-label=\"Lower\" hidden"), "{d}");
    // Links kept from before name the heading.
    assert!(d.contains("id=\"set-goal-h\""));
    // Someone who cannot set a goal has no dialog and no script.
    let html = page(&ev, false);
    assert!(!html.contains("id=\"set-goal\"") && !html.contains(crate::goal_tag()));
}

#[test]
fn a_link_opens_it_on_its_measure() {
    let mut ev = with(vec![]);
    ev.choices = vec![choice("a", "A"), choice("b", "B")];
    let form = GoalForm {
        kpi: Some("b".into()),
        ..GoalForm::default()
    };
    let html = page_with(&ev, true, Some(&form));
    let d = dialog(&html);
    assert!(d.contains(" open"), "{d}");
    assert!(option(d, "b").contains("selected") && !option(d, "a").contains("selected"));
    assert!(html.contains(crate::goal_tag()));
}

#[test]
fn a_goal_changes_in_the_same_dialog_and_keeps_its_measure() {
    let ev = with(vec![row(Some(0.064), range(0.04, 0.09))]);
    let form = GoalForm {
        change: Some("g1".into()),
        ..GoalForm::default()
    };
    let html = page_with(&ev, true, Some(&form));
    let d = dialog(&html);
    assert!(d.contains("Change the goal on Churn"), "{d}");
    assert!(d.contains("action=\"/p/d/goals/g1/change\""), "{d}");
    assert!(d.contains("name=\"kpi\" disabled"), "{d}");
    assert!(d.contains("value=\"8\"") && d.contains("value=\"2099-12-31\""));
    assert!(d.contains("At most") && d.contains("value=\"Ana\""), "{d}");
    // A goal that is not there opens nothing.
    let none = GoalForm {
        change: Some("g2".into()),
        ..GoalForm::default()
    };
    let mut ev = ev;
    ev.choices = vec![choice("a", "A")];
    let html = page_with(&ev, true, Some(&none));
    assert!(dialog(&html).contains("action=\"/p/d/goals\""));
}

#[test]
fn a_refusal_keeps_what_was_typed() {
    let mut ev = with(vec![]);
    ev.choices = vec![choice("a", "A"), choice("b", "B")];
    let errors = FormErrors::field("goal-target", "not a number")
        .keep("goal-kpi", "b")
        .keep("goal-target", "eight")
        .keep("goal-owner", "The web team")
        .keep("goal-guard1", "a");
    let form = GoalForm {
        errors,
        ..GoalForm::default()
    };
    let html = page_with(&ev, true, Some(&form));
    let d = dialog(&html);
    assert!(d.contains(" open"), "{d}");
    assert!(option(d, "b").contains("selected"), "{d}");
    for part in [
        "value=\"eight\"",
        "aria-invalid",
        "Not a number",
        "value=\"The web team\"",
        "<details class=\"goal-more\" open",
    ] {
        assert!(d.contains(part), "{part}: {d}");
    }
}
