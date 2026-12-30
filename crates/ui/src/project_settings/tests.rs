//! The tests of `project_settings.rs`, in their own file (#307).

#![allow(clippy::unwrap_used)]
use super::*;

/// A wired app without a server SDK, and without an error.
pub(super) fn arrived() -> openlens_engine::commands::setup::Arrivals {
    use openlens_engine::commands::setup::{Arrivals, Arrived, FeaturesSeen};
    let some = Arrived {
        count: 7,
        last_at: Some(1_700_000_000),
    };
    let none = Arrived::default();
    Arrivals {
        hours: 24,
        events: some,
        pages: some,
        clicks: some,
        browser_errors: none,
        server_requests: none,
        releases: some,
        features: Some(FeaturesSeen {
            count: 2,
            of: 3,
            last_at: some.last_at,
        }),
        logins: some,
        with_role: some,
        anonymous: none,
        map_version: Some(3),
    }
}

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
    v.edit = Some("address");
    v.errors =
        crate::FormErrors::field("project-url", "bad address").keep("project-url", "ftp://shop");
    let html = project_settings(&P, &v).into_string();
    assert!(html.contains("href=\"#project-url\""));
    let url = inputs(&html)
        .into_iter()
        .find(|t| t.contains("id=\"project-url\""))
        .unwrap();
    assert!(url.contains("aria-invalid=\"true\"") && url.contains("value=\"ftp://shop\""));
    assert!(url.contains("aria-describedby=\"project-url-error\""));
    assert!(html.contains("id=\"project-url-error\""));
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
        hook: DeployHook::default(),
        arrivals: Some(arrived()),
        via: Via::Agent,
        home: None,
        github: None,
        admin: true,
        wire: true,
        notice: None,
        yesterday: "2026-11-25",
        alerts: AlertsView::default(),
        shares: vec![],
        made: None,
        once: "0a1b",
        edit: None,
        counts: Some(CountsAs {
            map: Some(3),
            features: 12,
            left_after: None,
            anonymous: false,
        }),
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
        env_states: vec![],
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

/// A refused alerts save comes back with its line open and what was
/// typed; the other lines still say what is saved (#1420).
#[test]
fn a_refused_alerts_save_reopens_its_line_with_what_was_typed() {
    let mut v = view(SettingsTab::Alerts);
    v.edit = Some("down");
    v.errors = crate::FormErrors::form("bad health path")
        .keep("alerts-down_wait", "7")
        .keep("alerts-health_path", "nope");
    let html = project_settings(&P, &v).into_string();
    let line = open_line(&html, "down");
    assert!(line.contains("error-summary"), "{line}");
    assert!(
        line.contains(r#"value="7""#) && line.contains(r#"value="nope""#),
        "{line}"
    );
    assert_eq!(html.matches("nope").count(), 1, "only in its field");
}

/// The card with this id.
pub(crate) fn card_of(html: &str, id: &str) -> String {
    let card = &html[html.find(&format!("id=\"{id}\"")).unwrap()..];
    card[..card.find("</section>").unwrap()].to_owned()
}

/// Each line of the project has its own form, open alone (#1417).
#[test]
fn the_project_reads_as_values_and_each_line_edits_in_place() {
    let mut v = view(SettingsTab::General);
    v.app_url = Some("https://shop.example.com");
    let closed = card_of(&project_settings(&P, &v).into_string(), "project");
    assert!(closed.contains("<dd>Shop</dd>") && closed.contains("https://shop.example.com"));
    assert!(!closed.contains("<input"), "values, not fields: {closed}");
    for (key, field, other) in [
        ("name", "project-name", "project-url"),
        ("address", "project-url", "project-name"),
    ] {
        assert!(closed.contains(&format!("?edit={key}#line-{key}")), "{key}");
        v.edit = Some(key);
        let html = card_of(&project_settings(&P, &v).into_string(), "project");
        assert!(html.contains(&format!("id=\"{field}\"")), "{key}");
        assert!(!html.contains(&format!("id=\"{other}\"")), "{key}");
        assert!(html.contains(r#"<form method="post" action="/p/p1/settings">"#));
    }
    // A viewer reads the same values, with nothing to press.
    v.admin = false;
    let html = card_of(&project_settings(&P, &v).into_string(), "project");
    assert!(html.contains("<dd>Shop</dd>"));
    assert!(!html.contains("edit=") && !html.contains("<input") && !html.contains("Fetch again"));
}

/// An address nobody set is said to be detected.
#[test]
fn a_detected_address_is_not_shown_as_one_that_was_set() {
    let mut v = view(SettingsTab::General);
    let html = project_settings(&P, &v).into_string();
    assert!(html.contains("https://app.example.com") && html.contains("Detected from"));
    v.app_url = Some("https://shop.example.com");
    let html = project_settings(&P, &v).into_string();
    assert!(!html.contains("Detected from"), "{html}");
}

/// *Left* says whether its number is the default, and whom it counts.
#[test]
fn left_says_its_default_and_whom_it_counts() {
    let mut v = view(SettingsTab::General);
    let c = v.counts.unwrap();
    let page = |v: &SettingsView<'_>| project_settings(&P, v).into_string();
    let default = format!("{} days", openlens_featuremap::DEFAULT_CHURN_DAYS);
    let html = page(&v);
    assert!(html.contains(&default) && html.contains("This is the default"));
    assert!(html.contains("Churn and Retention") && !html.contains("measured in detail"));
    v.counts = Some(CountsAs {
        left_after: Some(30),
        anonymous: true,
        ..c
    });
    let html = page(&v);
    assert!(html.contains("30 days") && !html.contains("This is the default"));
    assert!(html.contains("Only people measured in detail count"));
    v.edit = Some("left");
    let html = page(&v);
    assert!(html.contains(r#"action="/p/p1/settings/left""#) && html.contains(r#"value="30""#));
    // Without a map there is nothing to change; unread is not empty.
    v.counts = Some(CountsAs { map: None, ..c });
    assert!(!page(&v).contains("settings/left"));
    v.counts = None;
    let html = page(&v);
    assert!(html.contains("could not be read") && !html.contains("No activity for"));
}

/// The open line of a tab.
fn open_line(html: &str, key: &str) -> String {
    let line = &html[html.find(&format!("id=\"line-{key}\"")).unwrap()..];
    line[..line.find("</form>").unwrap()].to_owned()
}

#[test]
fn each_alert_is_a_switch_that_sends_its_own_field_only() {
    let mut v = view(SettingsTab::Alerts);
    v.alerts.address = true;
    v.alerts.uptime_goal = Some(true);
    v.alerts.cert = true;
    let html = card_of(&project_settings(&P, &v).into_string(), "always");
    for (name, on) in [("down", false), ("cert", true), ("budget_spent", false)] {
        let next = if on { "off" } else { "on" };
        let field = format!(r#"name="{name}" value="{next}""#);
        let form = html.split("<form").find(|f| f.contains(&field)).unwrap();
        assert_eq!(inputs(form).len(), 1, "{name}");
        assert!(form.contains(&format!(r#"aria-checked="{on}""#)), "{form}");
    }
    v.admin = false;
    let html = card_of(&project_settings(&P, &v).into_string(), "always");
    assert!(!html.contains("<form") && html.contains("Off") && html.contains("On"));
}

/// #1369: what makes a release is on the Install page. A viewer reads it and
/// has no button; a URL just made is there once, and the dialog that rotates
/// it is not the one of the capture key.
#[test]
fn the_install_page_has_the_deploy_hook() {
    let mut v = view(SettingsTab::Install);
    let none = project_settings(&P, &v).into_string();
    assert!(none.contains(r#"id="deploy-hook""#) && !none.contains("Make the URL"));
    let set_up = r##"href="/p/p1/settings/install?edit=deploy-hook#deploy-hook""##;
    assert!(none.contains(set_up), "{none}");
    v.edit = Some("deploy-hook");
    let open = project_settings(&P, &v).into_string();
    assert!(open.contains("Make the URL") && open.contains(r#"id="deploy-hook""#));
    v.wire = false;
    let reader = project_settings(&P, &v).into_string();
    assert!(reader.contains("Not set up") && !reader.contains("releases/hook"));
    assert!(!reader.contains(set_up), "{reader}");
    v.wire = true;
    let url = "https://lens.example.com/hooks/deploy/dh_x";
    v.hook.made = Some(url);
    let made = project_settings(&P, &v).into_string();
    assert_eq!(made.matches(url).count(), 1, "{made}");
    v.hook.made = None;
    v.hook.since = Some("2026-11-20 10:00");
    v.confirm = Some(Confirm::Rotate);
    let key = project_settings(&P, &v).into_string();
    assert!(key.contains("Change the key?") && !key.contains("Rotate the deploy hook URL?"));
    v.pending = Pending::parse(Some("rotate"), Some("deploy-hook"));
    let hook = project_settings(&P, &v).into_string();
    assert!(hook.contains("Rotate the deploy hook URL?") && !hook.contains("Change the key?"));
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
    // It is there when what arrives could not be read.
    v.arrivals = None;
    v.hook = DeployHook::default();
    let alone = project_settings(&P, &v).into_string();
    assert_eq!(alone.matches(r#"id="deploy-hook""#).count(), 1, "{alone}");
}

#[test]
fn an_alert_that_cannot_watch_says_what_it_needs() {
    let mut v = view(SettingsTab::Alerts);
    v.alerts.uptime_goal = Some(false);
    let page = |v: &SettingsView<'_>| project_settings(&P, v).into_string();
    let html = page(&v);
    assert!(html.contains("Needs the address of the app") && html.contains("edit=address"));
    assert!(html.contains("No uptime goal yet") && html.contains(r#"href="/p/p1/uptime""#));
    v.alerts.address = true;
    v.alerts.uptime_goal = None;
    let html = page(&v);
    assert!(!html.contains("Needs the address"));
    assert!(html.contains("could not be read now") && !html.contains("No uptime goal yet"));
}

#[test]
fn the_wait_and_the_quiet_hours_open_on_their_line() {
    let mut v = view(SettingsTab::Alerts);
    v.alerts.down_wait = 4;
    v.alerts.health_path = "/".into();
    v.alerts.health_detected = Some("/healthz".into());
    v.alerts.quiet = Some((22, 7));
    v.edit = Some("down");
    let html = project_settings(&P, &v).into_string();
    let line = open_line(&html, "down");
    assert!(
        line.contains(r#"value="4""#) && line.contains("/healthz"),
        "{line}"
    );
    assert_eq!(inputs(&line).len(), 2);
    // In UTC, with the time of the reader beside it.
    let quiet = card_of(&html, "quiet");
    assert!(quiet.contains("22:00 to 07:00 UTC") && quiet.contains("Europe/Paris"));
    v.edit = Some("quiet");
    v.errors = crate::FormErrors::form("both hours").keep("alerts-quiet_start", "5");
    let line = open_line(&project_settings(&P, &v).into_string(), "quiet");
    assert!(
        line.contains("Both hours") && line.contains(r#"value="5" selected"#),
        "{line}"
    );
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
        // The scripts allowed: the add dialogs' focus (#1028 B2) and the
        // copy button of *Install*.
        let rest = crate::palette_script::without_palette(&html)
            .replace(crate::dialog_tag(), "")
            .replace(crate::copy_tag(), "");
        assert!(!rest.contains("<script"), "{tab:?}");
        // Each tab holds its settings, its dialogs, or (Install) the
        // key's danger zone (v3 B6).
        assert!(
            html.contains("class=\"srows\"")
                || html.contains("form-card")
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
    assert!(html.contains("Admins read, export and erase the data."));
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
