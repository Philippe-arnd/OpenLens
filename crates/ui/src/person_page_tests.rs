//! A person's page: its title, its days, and the two actions of an admin.
#![allow(clippy::unwrap_used)]

use super::*;

const P: ProjectInfo<'static> = ProjectInfo {
    id: "p1",
    name: "Shop",
    key: "pk_test",
};

fn page(who: &str, events: &[EventRow], admin: bool, confirm: Option<Confirm>) -> String {
    let view = PersonPage {
        who,
        name: None,
        person: None,
        roles: &[],
        replays: &[],
        events,
        plans: &[],
        story: None,
        activity: None,
        mood: &[],
    };
    person(&P, view, "UTC", admin, confirm).into_string()
}

/// The page itself, up to the part that is folded.
fn unfolded(html: &str) -> &str {
    let html = &html[html.find("<main").unwrap()..];
    &html[..html.find("<details class=\"card disclose\"").unwrap()]
}

#[test]
fn an_admin_takes_out_or_forgets_from_the_title() {
    let html = page("ana", &[], true, None);
    let head = unfolded(&html);
    let export = head.find("href=\"/p/p1/people/ana/export.json\"").unwrap();
    let forget = head
        .find("href=\"/p/p1/people/ana?confirm=forget\"")
        .unwrap();
    assert!(export < forget && forget < head.find("In short").unwrap());
    // Each action is there once, in no menu, and the page has no danger zone.
    assert_eq!(html.matches("?confirm=forget").count(), 1, "{html}");
    assert!(!head.contains("popover") && !html.contains("card danger"));
    let open = page("ana", &[], true, Some(Confirm::Forget));
    assert!(open.contains("<dialog") && open.contains("Forget forever"));
    assert!(!open.contains(" style="));
}

#[test]
fn a_viewer_gets_neither_action_nor_the_dialog() {
    let html = page("ana", &[], false, Some(Confirm::Forget));
    assert!(!html.contains("<dialog") && !html.contains("confirm=forget"));
    assert!(!html.contains("export.json") && !html.contains("Take out the data"));
}

/// An id that looks like an address is shown as the app sent it: no name and
/// no initials are made from it.
#[test]
fn the_title_is_the_id_as_the_app_sent_it() {
    let who = format!("ana.martin{}example.test", char::from(64));
    let html = page(&who, &[], false, None);
    assert!(html.contains(&format!("<h1>{who}</h1>")), "{html}");
    let main = &html[html.find("<main").unwrap()..];
    assert!(!main.contains("class=\"avatar") && !main.contains(">AM<"));
}

/// Their latest events only, folded, with a link to all of them (#590).
#[test]
fn the_latest_events_are_folded_with_a_link_to_all() {
    let rows: Vec<EventRow> = (0..LATEST + 40)
        .map(|i| EventRow {
            timestamp: format!("2026-11-26 {:02}:{:02}:00", 23 - i / 60, 59 - i % 60),
            uuid: format!("e{i}"),
            event: format!("ev-{i}"),
            distinct_id: "ana".into(),
            role: None,
            path: Some("/home".into()),
            feature: None,
            release: None,
            session_id: None,
            browser: None,
        })
        .collect();
    let html = page("ana", &rows, true, None);
    let listed = rows
        .iter()
        .filter(|r| html.contains(&format!(">{}<", r.event)))
        .count();
    assert!(listed > 0 && listed <= LATEST, "{listed}");
    assert!(html.contains(">ev-0<") && !unfolded(&html).contains("ev-0"));
    assert!(html.contains("href=\"/p/p1/events?person=ana&amp;days=90\""));
    // The trail ends on the person, its section one step back.
    let trail = &html[html.find("class=\"crumbs\"").unwrap()..];
    let trail = &trail[..trail.find("</nav>").unwrap()];
    assert!(trail.contains("aria-current=\"page\">ana<"), "{trail}");
    assert!(trail.contains("href=\"/p/p1/audience\""), "{trail}");
}

#[test]
fn each_day_is_a_square_and_a_word() {
    let day = |day: &str, active| Day {
        day: day.into(),
        active,
    };
    let days = [
        day("2025-12-01", None),
        day("2025-12-02", Some(true)),
        day("2025-12-03", Some(false)),
    ];
    let html = squares(&days, "1 of 3 days").into_string();
    for part in [
        "aria-label=\"Active on 1 of 3 days\"",
        "<strong>1 December 2025</strong>: not known any more",
        "<strong>2 December 2025</strong>: came",
        "<strong>3 December 2025</strong>: did not come",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert_eq!(html.matches("class=\"came\"").count(), 1);
    assert!(squares(&[], "0 of 0 days").into_string().is_empty());
}

#[test]
fn a_feature_gives_both_numbers_and_since_when_it_is_not_used() {
    let used = Used {
        key: "reports".into(),
        name: "Reports".into(),
        uses: 0,
        before: Some(6),
        not_since: Some("v2.4".into()),
    };
    let html = feature_line("p1", &used, 31).into_string();
    assert!(html.contains("Not since v2.4") && html.contains("Before: "));
    assert!(html.contains("href=\"/p/p1/features/reports\"") && html.contains(">6<"));
}
