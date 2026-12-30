//! The tests of `project_settings.rs`, in their own file (#307).

#![allow(clippy::unwrap_used)]
use super::*;

/// The `<input …>` tags of `html`, without their `<input `.
pub(crate) fn inputs(html: &str) -> Vec<&str> {
    html.split("<input ")
        .skip(1)
        .map(|t| &t[..t.find('>').unwrap_or(t.len())])
        .collect()
}

/// A failed save (#683): the summary links each field at fault, the
/// field says so, and what was typed replaces the stored value.
#[test]
fn failed_settings_forms_tie_each_error_to_its_field() {
    let mut v = view(SettingsTab::General);
    v.errors = crate::FormErrors::field("project-url", "bad address")
        .keep("project-url", "ftp://shop")
        .keep("project-name", "Shop 2");
    let html = project_settings(&P, &v).into_string();
    assert!(html.contains("href=\"#project-url\""));
    let url = inputs(&html)
        .into_iter()
        .find(|t| t.contains("id=\"project-url\""))
        .unwrap();
    assert!(url.contains("aria-invalid=\"true\"") && url.contains("value=\"ftp://shop\""));
    assert!(url.contains("aria-describedby=\"project-url-error\""));
    assert!(html.contains("id=\"project-url-error\""));
    let name = inputs(&html)
        .into_iter()
        .find(|t| t.contains("id=\"project-name\""))
        .unwrap();
    assert!(name.contains("value=\"Shop 2\"") && !name.contains("aria-invalid"));
    // Projects own no time zone (D-137): the form has no zone field.
    assert!(!html.contains("name=\"timezone\""));
    // The host rule of Environments, both fields at once.
    let mut v = view(SettingsTab::Environments);
    v.errors = crate::FormErrors::field("rule-host", "bad host").with_field("rule-env", "bad env");
    let html = project_settings(&P, &v).into_string();
    for id in ["rule-host", "rule-env"] {
        assert!(html.contains(&format!("href=\"#{id}\"")), "{id}");
        assert!(
            html.contains(&format!("aria-describedby=\"{id}-error\"")),
            "{id}"
        );
    }
    // No error, no summary.
    let fresh = project_settings(&P, &view(SettingsTab::General)).into_string();
    assert!(!fresh.contains("error-summary") && !fresh.contains("aria-invalid"));
}

/// Three required steps, `done` of them done, and two optional ones.
fn steps(done: usize) -> Vec<SetupStep> {
    let s = |label, done, required, href: &str| SetupStep {
        label,
        done,
        required,
        href: href.into(),
        detail: None,
        by: None,
    };
    vec![
        s("First event received", done > 0, true, "/s/install"),
        s("App address known", done > 1, true, "/s/general"),
        s("An alert channel", done > 2, true, "/s/alerts"),
        s("Releases detected", false, false, "/s/releases"),
        s("SMTP for emails", true, false, "/s/smtp"),
    ]
}

/// The `width` of the `<rect class="{class}">` in `html`.
fn rect_width(html: &str, class: &str) -> f64 {
    let at = html.find(&format!(r#"<rect class="{class}""#)).unwrap();
    let tag = &html[at..at + html[at..].find('>').unwrap()];
    let w = tag.split(r#"width=""#).nth(1).unwrap();
    w[..w.find('"').unwrap()].parse().unwrap()
}

/// The markup of the step labelled `label`.
fn step_block<'a>(html: &'a str, label: &str) -> &'a str {
    let at = html.find(&format!("<b>{label}</b>")).unwrap();
    let start = html[..at].rfind(r#"<div class="step "#).unwrap();
    let end = [r#"<div class="step "#, "<details", "</details>"]
        .iter()
        .filter_map(|m| html[at..].find(m))
        .min()
        .map_or(html.len(), |e| at + e);
    &html[start..end]
}

pub(crate) fn view(tab: SettingsTab) -> SettingsView<'static> {
    SettingsView {
        tab,
        timezone: "Europe/Paris",
        app_url: None,
        detected_url: Some("https://app.example.com"),
        host: "https://lens.example.com",
        checks: Some(&[]),
        hook: DeployHook::default(),
        home: None,
        map_version: None,
        admin: true,
        wire: true,
        notice: None,
        yesterday: "2026-11-25",
        alerts: AlertsView::default(),
        shares: vec![],
        made: None,
        once: "0a1b",
        setup: steps(1),
        releases: &[],
        environments: Some(openlens_engine::environments::Environments {
            days: 30,
            hosts: vec![],
            rules: vec![],
            unclassified: vec![],
            aliases: vec![],
            hidden: vec![],
            monitors: vec![],
        }),
        relabel: None,
        allow: None,
        allow_preview: None,
        status_page: None,
        confirm: None,
        errors: crate::FormErrors::new(),
        pending: None,
    }
}

const P: ProjectInfo<'static> = ProjectInfo {
    id: "p1",
    name: "Shop",
    key: "pk_test",
};

#[test]
fn the_setup_bar_grows_with_the_steps_done_and_stays_in_its_track() {
    let mut last = -1.0;
    for done in 0..=3 {
        let html = setup_progress(&steps(done), None).into_string();
        let (bar, track) = (rect_width(&html, "bar"), rect_width(&html, "track"));
        assert!(bar > last, "{done} done: {bar} after {last}");
        assert!((0.0..=track).contains(&bar), "{bar} in {track}");
        last = bar;
    }
    let all = setup_progress(&steps(3), None).into_string();
    assert!(rect_width(&all, "track") - rect_width(&all, "bar") < 1e-9);
    // Only optional steps: the bar is full, never past its track.
    let optional: Vec<SetupStep> = steps(0).into_iter().filter(|s| !s.required).collect();
    let html = setup_progress(&optional, None).into_string();
    assert!(rect_width(&html, "bar") <= rect_width(&html, "track"));
}

#[test]
fn done_steps_are_ticked_and_steps_to_do_keep_their_action() {
    for done in 0..=3 {
        let list = steps(done);
        let html = setup_progress(&list, None).into_string();
        for st in &list {
            let block = step_block(&html, st.label);
            let link = format!(r#"href="{}""#, st.href);
            if st.done {
                assert!(block.contains(r#"class="step done""#), "{block}");
                assert!(!block.contains(&link), "{block}");
            } else {
                // The next step also carries `next` (#841).
                assert!(block.contains(r#"class="step todo"#), "{block}");
                assert!(block.contains(&link), "{block}");
            }
        }
        assert_eq!(
            html.matches("step todo next").count(),
            usize::from(done < 3)
        );
        // One primary action at most: the next required step.
        let primary = html.matches("btn primary").count();
        assert_eq!(primary, usize::from(done < 3), "{done} done");
        // The optional steps are folded.
        let fold = html.find("<details").unwrap();
        assert!(html.find("<b>SMTP for emails</b>").unwrap() > fold);
    }
}

/// Once every required step is done, the checklist gives way to a
/// chip in the page header that counts every step and links to it
/// (v3 B6).
#[test]
fn the_setup_folds_into_a_header_chip_once_the_required_steps_are_done() {
    for done in 0..=3 {
        let mut v = view(SettingsTab::General);
        v.setup = steps(done);
        let html = project_settings(&P, &v).into_string();
        let card = html.contains(r#"aria-label="Setup""#);
        let chip = html.contains(r#"href="/p/p1/setup" title="The setup checklist""#);
        assert_eq!((card, chip), (done < 3, done == 3), "{done} done");
        if chip {
            // Every step counted, the optional ones too: 4 of 5 done.
            assert!(html.contains("Setup 4 of 5"), "{html}");
            // In the page header, after the title, before the cards.
            let at = html.find("Setup 4 of 5");
            assert!(html.find("Project settings</h1>") < at);
            assert!(at < html.find(r#"id="project""#));
        }
    }
}

/// A refused alerts save comes back with its dialog open and what was
/// typed; the rows above still say what is saved (v3 B6).
#[test]
fn a_refused_alerts_save_reopens_its_dialog_with_what_was_typed() {
    let mut v = view(SettingsTab::Alerts);
    let closed = project_settings(&P, &v).into_string();
    assert!(!crate::components::tests::dialog_of(&closed, "alerts-edit").contains(" open"));
    v.errors = crate::FormErrors::form("bad health path")
        .keep("alerts-down", "on")
        .keep("alerts-down_wait", "7")
        .keep("alerts-health_path", "nope");
    let html = project_settings(&P, &v).into_string();
    let dialog = crate::components::tests::dialog_of(&html, "alerts-edit");
    assert!(dialog.contains(" open"), "{dialog}");
    assert!(
        dialog.contains(r#"name="down_wait" min="1" max="60" value="7""#),
        "{dialog}"
    );
    assert!(dialog.contains(r#"value="nope""#), "{dialog}");
    let rows = &html[html.find(r#"id="alerts""#).unwrap()..];
    let rows = &rows[..rows.find("</section>").unwrap()];
    assert!(rows.contains("Nothing") && !rows.contains("nope"), "{rows}");
}

/// A setting reads as its value; Edit opens its form in a dialog,
/// posting to the same route; a failed save renders that dialog open,
/// its errors and what was typed inside (v3 B6).
#[test]
fn the_project_reads_as_values_and_edits_in_a_dialog() {
    let mut v = view(SettingsTab::General);
    v.app_url = Some("https://shop.example.com");
    let html = project_settings(&P, &v).into_string();
    let card = &html[html.find(r#"id="project""#).unwrap()..];
    let card = &card[..card.find("</section>").unwrap()];
    assert!(card.contains("<dd>Shop</dd>") && card.contains("https://shop.example.com"));
    assert!(card.contains(r#"popovertarget="project-edit""#), "{card}");
    assert!(!card.contains("<input"), "values, not fields: {card}");
    let dialog = crate::components::tests::dialog_of(&html, "project-edit");
    assert!(dialog.contains(r#"<form method="post" action="/p/p1/settings">"#));
    assert!(
        dialog.contains(" popover") && !dialog.contains(" open"),
        "{dialog}"
    );
    // A failed save: open, the summary and the typed value inside.
    v.errors =
        crate::FormErrors::field("project-url", "bad address").keep("project-url", "ftp://shop");
    let html = project_settings(&P, &v).into_string();
    let dialog = crate::components::tests::dialog_of(&html, "project-edit");
    assert!(
        dialog.contains(" open") && dialog.contains("error-summary"),
        "{dialog}"
    );
    assert!(dialog.contains(r#"value="ftp://shop""#));
    assert_eq!(
        html.matches("error-summary-h").count(),
        2,
        "one summary: id and its label"
    );
    // A viewer reads the same values, with no Edit and no form.
    v.admin = false;
    v.errors = crate::FormErrors::new();
    let html = project_settings(&P, &v).into_string();
    assert!(html.contains("<dd>Shop</dd>") && !html.contains("project-edit"));
}

#[test]
fn install_snippets_fold_under_the_check_once_events_arrive() {
    let waiting = project_settings(&P, &view(SettingsTab::Install)).into_string();
    assert!(!waiting.contains("install-more"));
    assert!(waiting.find("Script tag") < waiting.find("Wiring check"));
    // Without a map, the check names the command that exists.
    assert!(waiting.contains("openlens-cli features push"));
    let mut v = view(SettingsTab::Install);
    v.checks = Some(&[("Pageviews", 12, "add the script tag")]);
    let live = project_settings(&P, &v).into_string();
    let fold = live.find("<details class=\"install-more\"").unwrap();
    assert!(live.find("Wiring check").unwrap() < fold);
    assert!(live.find("Script tag").unwrap() > fold);
}

/// #1369: what makes a release is on the Install page. A viewer reads it and
/// has no button; a URL just made is there once, and the dialog that rotates
/// it is not the one of the capture key.
#[test]
fn the_install_page_has_the_deploy_hook() {
    let mut v = view(SettingsTab::Install);
    let none = project_settings(&P, &v).into_string();
    assert!(none.contains(r#"id="deploy-hook""#) && none.contains("Make the URL"));
    let url = "https://lens.example.com/hooks/deploy/dh_x";
    v.hook.made = Some(url);
    let made = project_settings(&P, &v).into_string();
    assert_eq!(made.matches(url).count(), 1, "{made}");
    v.hook.made = None;
    v.hook.since = Some("2026-11-20 10:00");
    v.confirm = Some(Confirm::Rotate);
    let key = project_settings(&P, &v).into_string();
    assert!(
        key.contains("Rotate the capture key?") && !key.contains("Rotate the deploy hook URL?")
    );
    v.pending = Pending::parse(Some("rotate"), Some("deploy-hook"));
    let hook = project_settings(&P, &v).into_string();
    assert!(
        hook.contains("Rotate the deploy hook URL?") && !hook.contains("Rotate the capture key?")
    );
    v.wire = false;
    let viewer = project_settings(&P, &v).into_string();
    assert!(viewer.contains("Set up on 2026-11-20 10:00"), "{viewer}");
    for gone in ["Rotate the URL", "Make the URL", "releases/hook"] {
        assert!(!viewer.contains(gone), "{gone}: {viewer}");
    }
    v.wire = true;
    v.hook = DeployHook {
        unread: true,
        ..DeployHook::default()
    };
    let unread = project_settings(&P, &v).into_string();
    assert!(unread.contains("The deploy hook could not be read now"));
    assert!(!unread.contains("Make the URL"), "{unread}");
}

#[test]
fn every_alert_type_is_a_switch_in_the_form_that_posts_the_alerts() {
    let html = project_settings(&P, &view(SettingsTab::Alerts)).into_string();
    let at = html.find(r#"action="/p/p1/settings/alerts""#).unwrap();
    let form = &html[at..at + html[at..].find("</form>").unwrap()];
    for name in ["down", "cert", "budget_spent", "email"] {
        let tag = inputs(form)
            .into_iter()
            .find(|t| t.contains(&format!(r#"name="{name}""#)))
            .unwrap();
        assert!(
            tag.contains(r#"type="checkbox""#) && tag.contains(r#"role="switch""#),
            "{name}: {tag}"
        );
    }
    for gone in ["traffic", "regressions", "failing", "budget_burn"] {
        assert!(!form.contains(&format!(r#"name="{gone}""#)), "{gone}");
    }
    // A threshold sits in the row of its alert type.
    let down = form
        .split("<li>")
        .find(|r| r.contains(r#"name="down""#))
        .unwrap();
    assert!(down.contains(r#"name="down_wait""#) && down.contains(r#"name="health_path""#));
}

#[test]
fn the_settings_tabs_need_no_inline_style_or_script() {
    for tab in [
        SettingsTab::General,
        SettingsTab::Install,
        SettingsTab::Alerts,
        SettingsTab::Sharing,
        SettingsTab::Environments,
        SettingsTab::Data,
    ] {
        let html = project_settings(&P, &view(tab)).into_string();
        assert!(!html.contains(" style="), "{tab:?}");
        // The one script allowed: the add dialogs' focus (#1028 B2).
        let rest = crate::palette_script::without_palette(&html).replace(crate::dialog_tag(), "");
        assert!(!rest.contains("<script"), "{tab:?}");
        // Each tab holds its settings, its dialogs, or (Install) the
        // key's danger zone (v3 B6).
        assert!(
            html.contains("form-card")
                || html.contains("form-body")
                || html.contains(crate::dialog_script::MARK)
                || html.contains("class=\"card danger\""),
            "{tab:?}"
        );
    }
}

#[test]
fn the_export_form_shows_to_admins_only() {
    let export = r#"action="/p/p1/export""#;
    let mut v = view(SettingsTab::Data);
    let html = project_settings(&P, &v).into_string();
    assert!(html.contains(export), "{html}");
    v.admin = false;
    let html = project_settings(&P, &v).into_string();
    assert!(!html.contains(export), "{html}");
    assert!(html.contains("Admins explore and export the data."));
}

/// Just before midnight UTC is the next day in Paris.
#[test]
fn a_link_expires_at_a_time_of_the_reader() {
    let end = chrono::DateTime::parse_from_rfc3339("2026-11-01T23:30:00Z").unwrap();
    let mut v = view(SettingsTab::Sharing);
    v.shares = vec![openlens_meta::ShareLink {
        id: "l1".into(),
        project: "p1".into(),
        scope: "board".into(),
        environment: "production".into(),
        release: None,
        embed: None,
        expires_at: Some(end.timestamp()),
        created_at: 0,
        created_by: "owner".into(),
        note: "For the board meeting".into(),
    }];
    let paris = project_settings(&P, &v).into_string();
    assert!(paris.contains("2026-11-02 00:30 (Paris)"), "{paris}");
    v.timezone = "UTC";
    let utc = project_settings(&P, &v).into_string();
    assert!(utc.contains("2026-11-01 23:30 (UTC)"), "{utc}");
}

#[test]
fn the_two_option_choices_keep_one_checked_radio() {
    // Sharing's "What" and an environment check's alert level.
    for (tab, name) in [
        (SettingsTab::Sharing, "scope"),
        (SettingsTab::Environments, "level"),
    ] {
        let html = project_settings(&P, &view(tab)).into_string();
        let field = format!(r#"name="{name}""#);
        let radios: Vec<&str> = inputs(&html)
            .into_iter()
            .filter(|t| t.contains(r#"type="radio""#) && t.contains(&field))
            .collect();
        assert!(radios.len() >= 2, "{name}");
        let checked = radios.iter().filter(|t| t.contains(" checked")).count();
        assert_eq!(checked, 1, "{name}");
    }
}
