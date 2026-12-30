//! People › Acquisition (#1355).

#![allow(clippy::unwrap_used)]

use super::*;
use openlens_engine::{AcquisitionName, AcquisitionReport, AcquisitionRow, AcquisitionSteps};

fn row(value: &str, users: i64, reached: i64) -> AcquisitionRow {
    AcquisitionRow {
        value: value.into(),
        users,
        reached,
        ..AcquisitionRow::default()
    }
}

/// 196 accounts created, with `rows`.
fn report(rows: Vec<AcquisitionRow>) -> AcquisitionReport {
    AcquisitionReport {
        rows,
        steps: AcquisitionSteps {
            visitors: 3210,
            accounts: 196,
            signup_rate: 0.058,
            first_success: 93,
            came_back: 105,
            ..AcquisitionSteps::default()
        },
        more_pages: false,
    }
}

fn page(r: &AcquisitionReport, by: &str, last: bool) -> String {
    let p = ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    };
    let f = Filters {
        role: Some("admin".into()),
        internal: true,
        ..Filters::default()
    };
    acquisition(&p, &Board::default(), &f, r, by, last).into_string()
}

/// The part of `html` from `from` to the next `to` after it.
fn part<'a>(html: &'a str, from: &str, to: &str) -> &'a str {
    let rest = &html[html.find(from).unwrap()..];
    &rest[..rest.find(to).unwrap()]
}

/// One choice is current in each group, and all of them keep the filters.
#[test]
fn the_choices_mark_one_each_and_keep_the_filters() {
    let r = report(vec![row("search", 40, 10)]);
    for (by, last, offered) in [
        ("channel", false, 3),
        ("page", true, 3),
        // These two have no choice of their own, and still answer.
        ("source", false, 4),
        ("referrer", true, 4),
    ] {
        let html = page(&r, by, last);
        let dims = part(&html, "aria-label=\"Group by\"", "</nav>");
        let visits = part(&html, "aria-label=\"Which visit\"", "</nav>");
        assert_eq!(dims.matches("href=").count(), offered, "{dims}");
        let touch = if last { "touch=last" } else { "touch=first" };
        for (nav, chosen) in [(dims, format!("by={by}")), (visits, touch.to_owned())] {
            assert_eq!(nav.matches("aria-current=\"true\"").count(), 1, "{nav}");
            let before = &nav[..nav.find("aria-current").unwrap()];
            let current = &before[before.rfind("href=\"").unwrap()..];
            assert!(current.contains(&chosen), "{current}");
            for href in nav.split("href=\"").skip(1) {
                let href = &href[..href.find('"').unwrap()];
                assert!(href.starts_with("/p/d/acquisition?by="), "{href}");
                for kept in ["env=production", "role=admin", "internal=1"] {
                    assert!(href.contains(kept), "{kept}: {href}");
                }
            }
        }
    }
}

#[test]
fn the_steps_have_their_share_and_the_accounts_without_a_landing() {
    let mut r = report(vec![row("search", 40, 10)]);
    r.steps.accounts_without_landing = 4;
    let html = page(&r, "channel", false);
    let steps = part(&html, "id=\"acq-habit\"", "</section>");
    for said in [
        "5.8% of the visitors",
        "47% of the accounts",
        "54% of the accounts",
        "4 of the accounts created have no known first page",
        "lower bound",
    ] {
        assert!(steps.contains(said), "{said}: {steps}");
    }
    assert!(steps.contains("acq-steps joined"), "{steps}");
}

/// Visitors of an average day, or with an id of one day, are not the people
/// who then make an account: the steps are not joined.
#[test]
fn the_steps_are_not_joined_when_the_people_are_not_the_same() {
    let mut days = report(vec![row("search", 40, 10)]);
    days.rows[0].visitors_average = Some(0.0);
    let html = page(&days, "channel", false);
    assert!(!html.contains("joined"), "{html}");
    assert!(html.contains("On an average day"), "{html}");
    let said = "People signed in anonymously are neither users nor visitors here";
    assert!(html.contains(said), "{html}");

    let mut daily = report(vec![row("search", 40, 10)]);
    daily.steps.cookieless = true;
    let html = page(&daily, "channel", false);
    assert!(!html.contains("joined") && !html.contains(said), "{html}");
    assert!(
        html.contains("gets a new id every day") && !html.contains("of the visitors"),
        "{html}"
    );
    assert!(!html.contains("Signup rate"), "{html}");
}

/// The rows come by the share that reached a success: the page shows the
/// most people first, and on equal people the better place first.
#[test]
fn the_place_that_brought_the_most_people_is_first() {
    let html = page(
        &report(vec![
            row("email", 2, 2),
            row("search", 40, 10),
            row("paid", 40, 5),
        ]),
        "channel",
        false,
    );
    let lines = part(&html, "class=\"err-heads\"", "</section>");
    let first = |name: &str| lines.find(&format!("<strong>{name}</strong>")).unwrap();
    assert!(first("Search engines") < first("Ads") && first("Ads") < first("Email"));
}

/// Two places are named only when their ranges do not meet.
#[test]
fn a_difference_is_said_only_when_it_is_clear() {
    let clear = report(vec![
        row("referral", 19, 14),
        row("search", 82, 39),
        row("paid", 33, 6),
    ]);
    let html = page(&clear, "channel", false);
    let said =
        "14 of 19 people from <strong>Other sites</strong>, 6 of 33 from <strong>Ads</strong>";
    assert!(html.contains(said), "{html}");
    let close = report(vec![row("email", 3, 2), row("paid", 9, 3)]);
    let html = page(&close, "channel", false);
    assert!(!html.contains("people from <strong>"), "{html}");
    let alone = report(vec![row("email", 30, 20)]);
    assert!(!page(&alone, "channel", false).contains("people from <strong>"));
}

#[test]
fn a_line_opens_on_its_visitors_and_its_names() {
    let mut one = row("search", 71, 30);
    one.visitors = 900;
    one.signed_up = 60;
    one.signup_rate = 0.0625;
    one.judged = 50;
    one.churned = 12;
    one.others = 4;
    one.names = vec![AcquisitionName {
        kind: "host".into(),
        name: "search.test".into(),
        people: 967,
    }];
    let html = page(&report(vec![one, row("(none)", 0, 0)]), "channel", false);
    let line = part(&html, "<details class=\"lline\"", "</details>");
    for said in ["search.test", "900", "12 of 50", "others 4", " at least"] {
        assert!(line.contains(said), "{said}: {line}");
    }
    let many: Vec<_> = (0..14).map(|i| row(&format!("/p{i}"), 20 - i, 1)).collect();
    let html = page(&report(many), "page", false);
    let (first, rest) = html.split_once("<summary>All 14</summary>").unwrap();
    let lines = |part: &str| part.matches("<details class=\"lline\"").count();
    assert_eq!((lines(first), lines(rest)), (10, 4));
}

#[test]
fn without_a_landing_the_page_says_what_is_missing() {
    let html = page(&report(Vec::new()), "channel", false);
    assert!(html.contains("No landing with a channel yet"), "{html}");
    assert!(!html.contains("id=\"acq-habit\""), "{html}");
}
