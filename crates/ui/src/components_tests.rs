//! The shared parts' tests: the dialogs, the context bar and its phone
//! sheet, the zone picker.

use super::*;

/// The rendered element with this `id`, from its start tag to the end
/// of the dialog holding it.
pub(crate) fn dialog_of(html: &str, id: &str) -> String {
    let at = format!("<dialog class=\"action-dialog\" id=\"{id}\"");
    html.find(&at)
        .and_then(|s| {
            html[s..]
                .find("</dialog>")
                .map(|e| html[s..s + e].to_owned())
        })
        .unwrap_or_default()
}

#[test]
fn the_button_opens_the_dialog_and_the_form_keeps_its_route() {
    let d = ActionDialog {
        id: "invite",
        icon: "user-plus",
        label: "Invite someone",
        action: "/users",
        submit: "Create the login link",
        note: html! {},
        open: false,
    };
    let html = action_dialog(&d, html! { input name="email"; }).into_string();
    assert!(html.contains(r#"<button class="btn" type="button" popovertarget="invite">"#));
    let dialog = dialog_of(&html, "invite");
    assert!(
        dialog.contains(" popover") && !dialog.contains(" open"),
        "{dialog}"
    );
    assert!(dialog.contains(r#"<form method="post" action="/users">"#));
    assert!(dialog.contains(r#"name="email""#));
    assert!(dialog.contains(r#"popovertargetaction="hide""#));
    // A failed post: open in the page, Cancel closes it without script.
    let open = action_dialog(&ActionDialog { open: true, ..d }, html! {}).into_string();
    let dialog = dialog_of(&open, "invite");
    assert!(dialog.contains(" open"), "{dialog}");
    assert!(dialog.contains(r#"formmethod="dialog""#));
    assert!(dialog.contains(r#"<form method="post" action="/users">"#));
}

/// Every dialog has a cross that closes it without a script, sent back by
/// the server or not, and it never sends the form.
#[test]
fn a_dialog_has_a_cross_that_never_sends_the_form() {
    let mut d = ActionDialog {
        id: "x",
        icon: "trash",
        label: "Erase the data",
        action: "/p/p1/erase",
        submit: "Erase",
        note: html! {},
        open: false,
    };
    let cross = |html: &str| {
        let at = html.find(r#"aria-label="Close""#).unwrap();
        let tag = &html[html[..at].rfind("<button").unwrap()..at];
        assert!(at < html.find(r#"<form method="post""#).unwrap(), "{html}");
        tag.to_owned()
    };
    let lost = "The recordings are lost.";
    let html = danger_dialog(&d, lost, html! {}).into_string();
    assert!(cross(&html).contains(r#"popovertargetaction="hide""#));
    // What is lost is said before the red button.
    let red = html.find("danger-solid").unwrap();
    assert!(html.find(lost).unwrap() < red && !html.contains("btn primary"));
    d.open = true;
    let html = danger_dialog(&d, lost, html! {}).into_string();
    assert!(cross(&html).contains(r#"formmethod="dialog""#));
}

/// The popover form labelled `label` in a rendered context bar.
pub(crate) fn pop_form(html: &str, label: &str) -> String {
    let at = format!(r#"aria-label="{label}""#);
    html.split("<form ")
        .skip(1)
        .filter_map(|s| s.split("</form>").next())
        .find(|s| s.contains(&at))
        .unwrap_or_default()
        .to_owned()
}

/// The name of the form of "Filters".
const MORE: &str = "Role, release and team";

fn filters() -> Filters {
    let day = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
    Filters {
        environment: "staging".into(),
        role: Some("admin".into()),
        release: Some("v2".into()),
        internal: true,
        window: openlens_engine::Window::Range {
            from: day("2026-10-01"),
            to: day("2026-10-31"),
        },
        ..Filters::default()
    }
}

#[test]
fn applying_one_chip_keeps_the_other_filters_in_the_url() {
    let f = filters();
    let html = context_bar("p1", &Board::default(), &f, "/breakdown?by=role", true).into_string();
    // Each chip's form: its own field(s), and every other active filter
    // (and the page's own query) as hidden inputs.
    let all = [
        ("by", "role"),
        ("env", "staging"),
        ("role", "admin"),
        ("release", "v2"),
        ("internal", "1"),
        ("from", "2026-10-01"),
        ("to", "2026-10-31"),
    ];
    for (label, own) in [
        ("Period", &["from", "to"][..]),
        ("Environment", &["env"][..]),
        (MORE, &["role", "release", "internal"][..]),
    ] {
        let form = pop_form(&html, label);
        assert!(
            form.contains(r#"action="/p/p1/breakdown""#),
            "{label}: {form}"
        );
        for (k, v) in all {
            let hidden = format!(r#"type="hidden" name="{k}" value="{v}""#);
            assert_eq!(
                form.contains(&hidden),
                !own.contains(&k),
                "{label} / {k}: {form}"
            );
        }
    }
    assert!(!html.contains("style="), "CSP: {html}");
    assert!(!html.contains("<script"), "{html}");
}

/// The board knows the roles of its period and its newest releases only:
/// a filter on another one stays selected in its chip and on the phone
/// sheet, so changing one filter there does not drop the others.
#[test]
fn a_filter_the_board_does_not_list_stays_selected() {
    let b = Board {
        environments: vec!["production".into(), "preview".into()],
        ..Board::default()
    };
    let html = context_bar("p1", &b, &filters(), "/audience", false).into_string();
    for (label, value) in [("Environment", "staging"), (MORE, "admin"), (MORE, "v2")] {
        let option = format!(r#"<option value="{value}" selected>{value}</option>"#);
        for form in [label, "Filters"] {
            let form = pop_form(&html, form);
            assert_eq!(form.matches(&option).count(), 1, "{label}: {form}");
        }
    }
    // The release the period starts at, when it is no longer among the
    // environment's newest.
    let since = Filters {
        window: openlens_engine::Window::Since {
            release: "v0".into(),
        },
        ..Filters::default()
    };
    let html = context_bar("p1", &b, &since, "", true).into_string();
    let link = r#"since=v0" aria-current="true">Since v0</a>"#;
    assert_eq!(html.matches(link).count(), 2, "both menus: {html}");
    let sheet = pop_form(&html, "Filters");
    assert!(
        sheet.contains(r#"type="hidden" name="since" value="v0""#),
        "{sheet}"
    );
    // The last 7 days go on from page to page; the default says nothing.
    for (window, kept) in [
        (openlens_engine::Window::Whole { days: 7 }, true),
        (openlens_engine::Window::DEFAULT_PAGE, false),
    ] {
        let f = Filters {
            window,
            ..Filters::default()
        };
        let html = context_bar("p1", &b, &f, "", true).into_string();
        let more = pop_form(&html, MORE);
        assert_eq!(more.contains(r#"name="window" value="7d""#), kept, "{more}");
    }
    // Without a filter, nothing is added.
    let html = context_bar("p1", &b, &Filters::default(), "", true).into_string();
    let more = pop_form(&html, MORE);
    // "All roles", "All releases", and the two of the team.
    assert_eq!(more.matches("<option").count(), 4, "{more}");
}

/// A filter in use is a word beside the bar: its link removes this one and
/// keeps the others.
#[test]
fn a_word_removes_its_filter_and_keeps_the_others() {
    let word = |html: &str, text: &str| {
        html.split(r#"<a class="chip word" "#)
            .skip(1)
            .find(|a| {
                a.split("</a>")
                    .next()
                    .is_some_and(|a| a.contains(&format!("</span>{text}<")))
            })
            .and_then(|a| a.split(r#"href=""#).nth(1))
            .and_then(|h| h.split('"').next())
            .unwrap_or_default()
            .replace("&amp;", "&")
    };
    let on = filters();
    let off = Filters {
        internal: false,
        ..filters()
    };
    let b = Board::default();
    let (on_html, off_html) = (
        context_bar("p1", &b, &on, "/audience", false).into_string(),
        context_bar("p1", &b, &off, "/audience", false).into_string(),
    );
    let all = [
        "env=staging",
        "role=admin",
        "release=v2",
        "internal=1",
        "from=2026-10-01",
        "to=2026-10-31",
    ];
    for (text, own) in [
        ("admin", "role=admin"),
        ("v2", "release=v2"),
        ("Team included", "internal=1"),
    ] {
        let link = word(&on_html, text);
        assert!(link.starts_with("/p/p1/audience?"), "{text}: {link}");
        for pair in all {
            assert_eq!(link.contains(pair), pair != own, "{text}, {pair}: {link}");
        }
    }
    // The team left out is the default: no word, and the form can count it.
    assert!(word(&off_html, "Team included").is_empty(), "{off_html}");
    let form = pop_form(&off_html, MORE);
    assert!(
        form.contains(r#"<option value="1">Team included</option>"#),
        "{form}"
    );
    // Off the board there is no period chip, but the window rides along.
    assert!(pop_form(&on_html, "Period").is_empty(), "{on_html}");
    assert!(
        pop_form(&on_html, MORE).contains(r#"name="from" value="2026-10-01""#),
        "{on_html}"
    );
}

#[test]
fn every_chip_is_anchored_to_its_popover_in_the_stylesheet() {
    let html = context_bar("p1", &Board::default(), &filters(), "", true).into_string();
    for id in ["period", "env", "filters"] {
        assert!(
            html.contains(&format!(r#"popovertarget="ctx-{id}""#)),
            "{id}: {html}"
        );
        assert!(
            html.contains(&format!(r#"id="ctx-{id}-btn""#)),
            "{id}: {html}"
        );
        assert!(html.contains(&format!(r#"id="ctx-{id}""#)), "{id}: {html}");
        assert!(
            crate::CSS.contains(&format!("#ctx-{id}-btn {{ anchor-name: --ctx-{id}; }}")),
            "{id}"
        );
        assert!(
            crate::CSS.contains(&format!("#ctx-{id} {{ position-anchor: --ctx-{id}; }}")),
            "{id}"
        );
    }
    assert_eq!(
        html.matches(r#"type="date""#).count(),
        html.matches(r#"aria-describedby="period-date-format""#)
            .count(),
        "{html}"
    );
}

/// The phone sheet (#801): every filter in one form with one Apply,
/// the environment among them and shown in the bar, the page's own
/// query kept, and the button counting what differs from the defaults.
#[test]
fn the_phone_sheet_sets_every_filter_at_once_and_counts_the_changed_ones() {
    let b = Board {
        environments: vec!["staging".into()],
        ..Board::default()
    };
    let html = context_bar("p1", &b, &filters(), "/breakdown?by=role", false).into_string();
    let sheet = pop_form(&html, "Filters");
    assert!(sheet.contains(r#"action="/p/p1/breakdown""#), "{sheet}");
    for field in ["env", "role", "release", "internal"] {
        assert!(
            sheet.contains(&format!(r#"<select name="{field}">"#)),
            "{field}: {sheet}"
        );
    }
    assert!(sheet.contains(r#"<option value="production">"#), "{sheet}");
    assert!(
        sheet.contains(r#"<option value="staging" selected>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"type="hidden" name="by" value="role""#),
        "{sheet}"
    );
    // Off the board the window rides along, unchanged.
    assert!(
        sheet.contains(r#"type="hidden" name="from" value="2026-10-01""#),
        "{sheet}"
    );
    assert!(sheet.contains(r#"type="submit">Apply<"#), "{sheet}");
    assert!(html.contains(r#"popovertarget="ctx-sheet""#), "{html}");
    assert!(html.contains(r#"id="ctx-sheet" popover"#), "{html}");
    assert!(
        html.contains(r#"class="env-badge""#) && html.contains("</span>staging</span>"),
        "{html}"
    );
    // Four filters differ from the defaults: env, role, release, team.
    let count = |h: &str| {
        h.split(r#"class="filters-btn""#)
            .nth(1)
            .and_then(|s| s.split("</button>").next())
            .unwrap_or_default()
            .to_owned()
    };
    assert!(count(&html).ends_with("Filters · 4"), "{html}");
    let plain = context_bar("p1", &b, &Filters::default(), "", true).into_string();
    assert!(count(&plain).ends_with("Filters"), "{plain}");
    // On the board the period is in the sheet too, and counted.
    let board = context_bar("p1", &b, &filters(), "", true).into_string();
    assert!(count(&board).ends_with("Filters · 5"), "{board}");
    let sheet = pop_form(&board, "Filters");
    assert!(
        sheet.contains(r#"type="date" name="from" value="2026-10-01""#),
        "{sheet}"
    );
    assert_eq!(
        board.matches(r#"id="period-date-format""#).count(),
        1,
        "{board}"
    );
}

/// The zone picker after a failed form (#683, on *My profile*): the
/// select points at its message, and a zone typed that the list does
/// not know stays picked. Moved here from the project settings test
/// when projects lost their zone (D-137).
#[test]
fn a_failed_zone_ties_its_error_and_keeps_what_was_typed() {
    let er = crate::FormErrors::field("me-tz", "bad zone").keep("me-tz", "Mars/Olympus");
    let html = zone_field("timezone", "me-tz", "Mars/Olympus", None, &er).into_string();
    let at = html.find("id=\"me-tz\"").unwrap();
    let tz = &html[html[..at].rfind('<').unwrap()..];
    let tz = &tz[..tz.find('>').unwrap()];
    assert!(tz.starts_with("<select") && tz.contains("aria-invalid=\"true\""));
    assert!(tz.contains("aria-describedby=\"me-tz-error\""));
    assert!(html.contains("id=\"me-tz-error\""));
    assert!(html.contains("value=\"Mars/Olympus\" selected"));
}
