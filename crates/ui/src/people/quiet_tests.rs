//! *Going quiet* and the flag for these people (#1353).

use std::collections::HashMap;

use super::*;
use openlens_engine::churn::Quiet;
use openlens_engine::commands::people::Beside;
use openlens_engine::{ChurnReport, QuietUser};

/// `n` quiet people, listed with `limits`.
fn page(n: i64, limits: Quiet, x: &ChurnExtras) -> String {
    let p = ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    };
    let f = Filters {
        role: Some("member".into()),
        ..Filters::default()
    };
    let c = ChurnReport {
        window: 14,
        quiet: (0..n)
            .map(|i| QuietUser {
                distinct_id: format!("user-{i}"),
                role: Some("member".into()),
                last_day: "2026-12-01".into(),
                idle_days: 20 - i,
                recent_days: 1,
                before_days: 9,
            })
            .collect(),
        quiet_matched: n,
        quiet_filter: limits,
        ..ChurnReport::default()
    };
    churn(&p, &Board::default(), &f, &c, x).into_string()
}

fn admin() -> ChurnExtras {
    ChurnExtras {
        admin: true,
        exit: Some(Vec::new()),
        audiences: Some(Vec::new()),
        beside: Some(HashMap::new()),
        ..ChurnExtras::default()
    }
}

/// The card of the quiet people.
fn card(html: &str) -> &str {
    let at = html.find("id=\"quiet\"").unwrap();
    let end = html[at..].find("page-more").unwrap();
    &html[at..at + end]
}

/// The value that the field `name` of the filter's form holds.
fn limit<'a>(card: &'a str, name: &str) -> &'a str {
    let at = card
        .find(&format!("type=\"number\" name=\"{name}\""))
        .unwrap();
    let value = card[at..].split_once("value=\"").unwrap().1;
    value.split_once('"').unwrap().0
}

#[test]
fn the_page_sets_no_limit_of_its_own() {
    let html = page(8, Quiet::default(), &admin());
    let card = card(&html);
    assert!(card.contains("the longest silence first"), "{card}");
    assert_eq!(
        (limit(card, "idle_days"), limit(card, "min_drop")),
        ("", "")
    );
    for word in ["Make the flag", "quiet.csv", "days or more"] {
        assert!(!card.contains(word), "{word}: {card}");
    }
    // The button leads to the first limit.
    let to = card.split_once("Make a flag for them").unwrap().0;
    let href = to.rsplit_once("class=\"btn\" href=\"#").unwrap().1;
    let id = href.split_once('"').unwrap().0;
    assert!(card.contains(&format!("id=\"{id}\"")), "{card}");
}

#[test]
fn five_people_are_shown_and_the_others_are_folded() {
    let html = page(8, Quiet::default(), &admin());
    let (first, rest) = card(&html).split_once("<summary>All 8</summary>").unwrap();
    let lines = |part: &str| part.matches("/p/d/people/user-").count();
    assert_eq!((lines(first), lines(rest)), (5, 3));
    let few = page(5, Quiet::default(), &admin());
    assert!(!few.contains("All 5"), "{few}");
}

#[test]
fn a_person_has_their_days_and_only_an_account_that_can_be_named() {
    let yesterday = chrono::Utc::now().date_naive() - chrono::Duration::days(1);
    let known = |account: Option<&str>| Beside {
        days: vec![yesterday.to_string()],
        account: account.map(str::to_owned),
        small_account: account.is_none(),
    };
    let x = ChurnExtras {
        beside: Some(HashMap::from([
            ("user-0".to_owned(), known(Some("Acme"))),
            ("user-1".to_owned(), known(None)),
        ])),
        ..admin()
    };
    let html = page(3, Quiet::default(), &x);
    let card = card(&html);
    assert!(card.contains("Acme · member"), "{card}");
    assert!(card.contains("Small account · member"), "{card}");
    assert_eq!(card.matches("1 active day of 28").count(), 2, "{card}");
    assert!(card.contains("1 active day, 9 before") && card.contains("Quiet 20 days"));
    let unread = page(
        3,
        Quiet::default(),
        &ChurnExtras {
            beside: None,
            ..admin()
        },
    );
    assert!(unread.contains("could not be read now"), "{unread}");
}

/// The list, the exports and the flag are about the same people, and only
/// an admin has the last two.
#[test]
fn the_flag_and_the_exports_keep_the_limits_and_the_filters() {
    let limits = Quiet {
        idle_days: Some(7),
        min_drop: Some(3),
    };
    let html = page(2, limits, &admin());
    let shown = card(&html);
    for part in [
        "role=member",
        "name=\"idle_days\" value=\"7\"",
        "name=\"min_drop\" value=\"3\"",
        "name=\"role\" value=\"member\"",
        "The flag starts off. Its list is frozen: the 2 people",
        "popovertarget=\"quiet-flag\"",
    ] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    assert!(!shown.contains(" open"), "{shown}");
    let reader = ChurnExtras {
        admin: false,
        ..admin()
    };
    let html = page(2, limits, &reader);
    let shown = card(&html);
    assert!(shown.contains("user-1"));
    assert!(!shown.contains("quiet.csv") && !shown.contains("quiet-flag"));
}

#[test]
fn a_refused_flag_opens_its_dialog_with_the_reason_and_what_was_typed() {
    let x = ChurnExtras {
        flag_errors: FormErrors::field(HOLDOUT_FIELD, "Give a share between 0 and 50.")
            .keep(HOLDOUT_FIELD, "80"),
        ..admin()
    };
    let html = page(0, Quiet::default(), &x);
    let at = html
        .find("<dialog class=\"action-dialog\" id=\"quiet-flag\"")
        .unwrap();
    let dialog = &html[at..at + html[at..].find("</dialog>").unwrap()];
    assert!(
        dialog[..dialog.find('>').unwrap()].contains(" open"),
        "{dialog}"
    );
    assert!(
        dialog.contains("error-summary") && dialog.contains("value=\"80\""),
        "{dialog}"
    );
}

/// A name that the app gave comes first, and the id stays beside it.
#[test]
fn a_person_with_a_name_is_called_by_it() {
    let x = ChurnExtras {
        people: HashMap::from([("user-0".to_owned(), "Lena <Fischer>".to_owned())]),
        ..admin()
    };
    let html = page(2, Quiet::default(), &x);
    let card = card(&html);
    assert!(
        card.contains("<strong><bdi>Lena &lt;Fischer&gt;</bdi></strong>"),
        "{card}"
    );
    assert!(card.contains("/p/d/people/user-0") && !card.contains("<strong>user-0"));
    let id = r#"<bdi class="who-id muted small" title="user-0">user-0</bdi>"#;
    assert!(card.contains(id), "a name never hides the id: {card}");
    assert!(card.contains("<strong>user-1</strong>"), "{card}");
}
