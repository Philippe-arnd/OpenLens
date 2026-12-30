//! What the bar says of the filters in use and of the period. The rest of its
//! tests are in `components_tests.rs`, with those of the phone's sheet.

use super::*;

fn on(role: Option<&str>, release: Option<&str>) -> Filters {
    Filters {
        environment: "production".into(),
        role: role.map(str::to_owned),
        release: release.map(str::to_owned),
        window: Window::DEFAULT_PAGE,
        ..Filters::default()
    }
}

/// The content of the button that opens `#ctx-<id>`.
fn button(html: &str, id: &str) -> String {
    let start = html.find(&format!(r#"id="ctx-{id}-btn""#)).unwrap();
    let rest = &html[start..];
    rest[..rest.find("</button>").unwrap()].to_owned()
}

#[test]
fn the_label_says_how_many_filters_are_on_and_each_is_a_word() {
    let b = Board::default();
    let two = context_bar("p1", &b, &on(Some("admin"), Some("v2")), "/routes", false);
    let two = two.into_string();
    assert!(button(&two, "filters").contains("Filters · 2<"), "{two}");
    assert_eq!(two.matches(r#"class="chip word""#).count(), 2, "{two}");
    // Without a script, Apply sends the form.
    let form = crate::components::tests::pop_form(&two, "Role, release and team");
    assert!(form.contains(r#"method="get" action="/p/p1/routes""#));
    assert!(form.contains(r#"type="submit">Apply<"#), "{form}");
    let none = context_bar("p1", &b, &on(None, None), "/routes", false).into_string();
    assert!(!button(&none, "filters").contains('·'), "{none}");
    assert!(!none.contains("chip word"), "{none}");
}

/// A page picks its period, or says the days it always reads: never a button
/// that does nothing.
#[test]
fn a_fixed_period_is_a_text_and_not_a_button() {
    let b = Board::default();
    let f = on(None, None);
    let fixed = context_bar("p1", &b, &f, "/breakdown?by=role", false).into_string();
    assert!(!fixed.contains("ctx-period"), "{fixed}");
    let text = r#"<span class="fixed-period"><span class="sr-only">Period: </span>Last 30 days"#;
    assert!(fixed.contains(text), "{fixed}");
    assert!(fixed.contains("Period: Last 30 days"), "the sheet: {fixed}");
    let own = context_bar("p1", &b, &f, "/events", false).into_string();
    assert!(!own.contains("fixed-period") && !own.contains("ctx-period"));
    // A page that reads the period has its button, whatever its path.
    let picks = context_bar("p1", &b, &f, "/churn", true).into_string();
    assert!(picks.contains(r#"id="ctx-period-btn""#) && !picks.contains("fixed-period"));
}

#[test]
fn the_period_menu_offers_two_lengths_a_release_and_two_dates() {
    let b = Board {
        window: Some(openlens_engine::BoardWindow {
            releases: vec!["v2".into()],
            label: "Last 28 days".into(),
            ..openlens_engine::BoardWindow::default()
        }),
        ..Board::default()
    };
    let html = context_bar("p1", &b, &on(Some("admin"), None), "", true).into_string();
    let start = html.find(r#"id="ctx-period""#).unwrap();
    let menu = &html[start..start + html[start..].find("</form>").unwrap()];
    let kept = r#"href="/p/p1?env=production&amp;role=admin"#;
    for link in [
        format!(r#"{kept}" aria-current="true">Last 28 days"#),
        format!(r#"{kept}&amp;window=7d">Last 7 days"#),
        format!(r#"{kept}&amp;since=v2">Since v2"#),
    ] {
        assert!(menu.contains(&link), "{link}: {menu}");
    }
    // Whole days end yesterday: today is a choice of its own.
    assert!(menu.contains(r#"">Today</a>"#), "{menu}");
    assert!(menu.contains(r#"name="from""#) && menu.contains(r#"name="to""#));
    assert!(button(&html, "period").contains("Last 28 days"), "{html}");
}
