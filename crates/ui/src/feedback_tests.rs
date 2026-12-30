//! Feedback and finish (#1028 B4): the flash message stays an inline
//! banner without script, the filter forms keep their Apply button, and an
//! empty list shows one icon, one sentence and at most one action.

#![allow(clippy::unwrap_used)]

use super::*;

fn demo() -> ProjectInfo<'static> {
    ProjectInfo {
        id: "d",
        name: "Demo",
        key: "k",
    }
}

/// The forms of `html` that `filters.js` enhances, each up to `</form>`.
fn marked_forms(html: &str) -> Vec<&str> {
    html.split("<form ")
        .skip(1)
        .map(|f| &f[..f.find("</form>").unwrap()])
        .filter(|f| f.contains(crate::filters_script::MARK))
        .collect()
}

#[test]
fn a_flash_stays_a_banner_and_only_its_page_loads_the_toast_script() {
    let banner = flash("Saved.").into_string();
    assert!(banner.starts_with(crate::toast_script::MARK), "{banner}");
    assert!(banner.contains(r#"role="status">Saved.</p>"#), "{banner}");
    let saved = layout("Team", None, html! { (flash("Saved.")) }).into_string();
    // Without script the page shows the banner where it always was.
    assert!(saved.contains(&banner) && saved.contains(crate::toast_tag()));
    // An error is not a flash: it stays inline and loads no toast.
    let failed = layout(
        "Team",
        None,
        html! { p.alert role="alert" { "Try again." } },
    )
    .into_string();
    assert!(!failed.contains(crate::toast_tag()) && !failed.contains("flash"));
}

#[test]
fn a_failed_channel_test_is_never_a_toast() {
    let listing = openlens_engine::commands::alert_channels::Listing {
        inherit: None,
        channels: Vec::new(),
    };
    let card = ChannelsCard {
        listing: &listing,
        action: "/settings/alerts/channels".into(),
        project: None,
        admin: true,
        pending: None,
        projects: &[],
        failed: None,
        open: None,
        timezone: "UTC",
        email: None,
        edit: None,
    };
    let page = |n: &str| alert_channels_page(&card, Some(n)).into_string();
    assert!(page("Alert channel saved.").contains(crate::toast_script::MARK));
    let failed = page(CHANNEL_TEST_FAILED);
    assert!(failed.contains(CHANNEL_TEST_FAILED) && !failed.contains(crate::toast_script::MARK));
}

/// The Events page with no line and no count.
fn no_events<'a>(
    query: &'a openlens_engine::EventQuery,
    people: &'a crate::PeopleNames,
) -> EventsView<'a> {
    EventsView {
        people,
        rows: &[],
        declared: &[],
        query,
        next: None,
        curve: Curve::Unread,
    }
}

#[test]
fn the_filter_forms_keep_their_apply_button_without_script() {
    let f = Filters {
        tz: "UTC".into(),
        ..Filters::default()
    };
    let eq = openlens_engine::EventQuery {
        limit: 100,
        ..Default::default()
    };
    let html = events(
        &demo(),
        &Board::default(),
        &f,
        &no_events(&eq, &Default::default()),
    )
    .into_string();
    let forms = marked_forms(&html);
    // The forms of the filter bar apply themselves with script.
    assert!(forms.len() > 1, "{html}");
    assert!(html.contains(crate::filters_tag()));
    for form in forms {
        // Rendered visible: only filters.js hides it, and only where no
        // field needs typing.
        let button = |word: &str| form.contains(&format!(r#"type="submit">{word}</button>"#));
        assert!(button("Apply") || button("Search"), "{form}");
    }
    let plain = layout("Team", Some(&demo()), html! {}).into_string();
    assert!(marked_forms(&plain).is_empty() && !plain.contains(crate::filters_tag()));
}

#[test]
fn an_empty_state_has_one_icon_one_sentence_and_at_most_one_action() {
    let with =
        empty_state("flag", "No goal yet.", Some(("Add a goal", "/p/d/goals"))).into_string();
    assert!(with.contains(r##"class="chip-icon"><svg"##) && with.contains("#i-flag"));
    assert_eq!(with.matches("<p>").count(), 1);
    assert_eq!(with.matches("<a ").count(), 1);
    assert!(with.contains(r#"href="/p/d/goals">Add a goal</a>"#));
    let without = empty_state("flag", "No goal yet.", None).into_string();
    assert_eq!(without.matches("<a ").count(), 0);
}

#[test]
fn an_empty_event_list_offers_to_clear_only_an_active_filter() {
    let f = Filters {
        tz: "UTC".into(),
        ..Filters::default()
    };
    let page = |family: Option<&str>| {
        let eq = openlens_engine::EventQuery {
            family: family.map(str::to_owned),
            limit: 100,
            ..Default::default()
        };
        events(
            &demo(),
            &Board::default(),
            &f,
            &no_events(&eq, &Default::default()),
        )
        .into_string()
    };
    let plain = page(None);
    let filtered = page(Some("error"));
    for html in [&plain, &filtered] {
        assert!(html.contains("class=\"card empty-state\""), "{html}");
    }
    assert!(!plain.contains("Clear the filters") && filtered.contains("Clear the filters"));
}
