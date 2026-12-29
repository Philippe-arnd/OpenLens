//! Tests of the shell, moved out of `shell.rs` for the 1000-line limit
//! (#307) as is.

#![allow(clippy::unwrap_used)]
use super::*;

#[test]
fn breadcrumbs_follow_the_section_and_the_instance_pages() {
    let p = ProjectInfo {
        id: "d",
        name: "Demo",
        key: "k",
    };
    let c = Crumbs::of("Heatmap", Some(&p)).render().into_string();
    assert!(c.contains("aria-label=\"Breadcrumb\""));
    assert!(c.contains("href=\"/projects\""));
    assert!(c.contains("href=\"/p/d\""));
    assert!(c.contains("href=\"/p/d/events\">Behaviour"));
    assert!(c.contains("aria-current=\"page\">Heatmap"));
    let i = Crumbs::of("Storage and backups", None)
        .render()
        .into_string();
    assert!(i.contains("Administration") && i.contains("aria-current=\"page\">Storage"));
    assert!(
        Crumbs::of("Focus board", Some(&p))
            .render()
            .into_string()
            .contains("aria-current=\"page\">Demo")
    );
    assert!(
        instance_tabs("AI")
            .into_string()
            .contains("href=\"/settings/ai\" aria-current=\"page\"")
    );
    // #883: the audit log is an Administration tab, not a page reached
    // only from a button on Projects.
    assert!(
        instance_tabs("Audit log")
            .into_string()
            .contains("href=\"/audit\" aria-current=\"page\"")
    );
    assert!(instance_tabs("Events").into_string().is_empty());
    // #438: the profile is its own scope, not an instance tab.
    let me = Crumbs::of("Appearance", None).render().into_string();
    assert!(
        me.contains("href=\"/me\">My profile") && me.contains("aria-current=\"page\">Appearance")
    );
    let tabs = instance_tabs("Appearance").into_string();
    assert!(tabs.contains("/me/appearance") && !tabs.contains("/settings/ai"));
    // Every settings page is in exactly one scope.
    let project: Vec<&str> = NAV
        .iter()
        .filter(|g| g.label == "Settings")
        .flat_map(|g| g.tabs.iter().flat_map(|t| t.2.iter().copied()))
        .collect();
    let all: Vec<&str> = project
        .iter()
        .copied()
        .chain(
            INSTANCE_TABS
                .iter()
                .chain(PROFILE_TABS)
                .flat_map(|t| t.2.iter().copied()),
        )
        .collect();
    let unique: std::collections::HashSet<_> = all.iter().collect();
    assert_eq!(unique.len(), all.len());
    assert!(project.len() > 1);
}

#[test]
fn the_sidebar_has_distinct_icons_and_every_page_keeps_its_url() {
    let icons: std::collections::HashSet<_> = NAV.iter().map(|g| g.icon).collect();
    assert_eq!(icons.len(), NAV.len(), "one distinct icon per entry");
    // One digit per access key (#621: nine entries, 1–9).
    assert!(NAV.len() <= 9);
    let paths: Vec<_> = NAV
        .iter()
        .flat_map(|g| g.tabs.iter().map(|t| t.0))
        .collect();
    for old in [
        "",
        "/ask",
        "/live",
        "/uptime",
        "/rules",
        "/events",
        "/pages",
        "/errors",
        "/replays",
        "/flags",
        "/surveys",
        "/audience",
        "/acquisition",
        "/forms",
        "/churn",
        "/goals",
        "/tickets",
        "/timeline",
        "/releases",
        "/revenue",
        "/flows",
        "/features",
        "/digest",
        "/settings",
    ] {
        assert!(paths.contains(&old), "{old} is reachable");
    }
}

#[test]
fn a_page_shows_its_section_tabs_with_the_current_one_marked() {
    let p = ProjectInfo {
        id: "default",
        name: "Demo",
        key: "k",
    };
    let html = section_tabs("Heatmap", &p).into_string();
    assert!(html.contains("aria-label=\"Behaviour\""));
    assert!(html.contains("href=\"/p/default/heatmap\" aria-current=\"page\""));
    assert!(html.contains("href=\"/p/default/forms\""));
    assert!(
        section_tabs("Ask", &p).into_string().is_empty(),
        "one page, no tabs"
    );
    assert!(
        section_tabs("Focus board", &p).into_string().is_empty(),
        "the board"
    );
    assert_eq!(
        group_of("Focus board").map(|g| g.label),
        Some("Focus board")
    );
}

/// A project may bear the name of a page: that page still says where it
/// is, and the menu does not take it for the board.
#[test]
fn a_project_named_like_a_page_keeps_that_page_in_its_section() {
    let p = ProjectInfo {
        id: "d",
        name: "Heatmap",
        key: "k",
    };
    let trail = Crumbs::of("Heatmap", Some(&p)).render().into_string();
    assert!(
        trail.contains("href=\"/p/d\">Heatmap<")
            && trail.contains("href=\"/p/d/events\">Behaviour<")
            && trail.contains("aria-current=\"page\">Heatmap<"),
        "{trail}"
    );
    let tabs = section_tabs("Heatmap", &p).into_string();
    assert!(
        tabs.contains("href=\"/p/d/heatmap\" aria-current=\"page\""),
        "{tabs}"
    );
    let html = layout("Heatmap", Some(&p), html! {}).into_string();
    assert!(
        html.contains("title=\"Behaviour\" aria-current=\"page\"")
            && !html.contains("title=\"Focus board\" aria-current=\"page\""),
        "{html}"
    );
    // A page outside the sections, too.
    let p = ProjectInfo {
        name: "Person",
        ..p
    };
    let trail = Crumbs::of("Person", Some(&p)).render().into_string();
    assert!(
        trail.contains("aria-current=\"page\">Person<") && trail.contains("href=\"/p/d\""),
        "{trail}"
    );
}

fn demo() -> ProjectInfo<'static> {
    ProjectInfo {
        id: "d",
        name: "demo",
        key: "k",
    }
}

#[test]
fn a_project_without_an_icon_gets_its_monogram_not_an_image() {
    for (name, letter) in [("demo", "D"), ("  zebra", "Z"), ("9 lives", "9")] {
        let p = ProjectInfo {
            id: "d",
            name,
            key: "k",
        };
        let html = layout("Events", Some(&p), html! {}).into_string();
        assert!(
            html.contains(&format!(
                "class=\"monogram\" aria-hidden=\"true\">{letter}<"
            )),
            "{name}"
        );
        assert!(
            !html.contains("picon") && !html.contains("/d/icon"),
            "{name}"
        );
    }
}

#[test]
fn the_current_section_is_marked_and_no_access_key_is_set() {
    let html = layout("Events", Some(&demo()), html! {}).into_string();
    assert!(
        !html.contains("accesskey"),
        "access keys can collide with screen readers"
    );
    assert!(html.contains("title=\"Behaviour\" aria-current=\"page\""));
}

/// The phone menu (#684) names every destination, and is a native
/// popover: no script needed.
#[test]
fn a_project_page_title_names_the_project_and_an_instance_page_does_not() {
    let html = layout("Events", Some(&demo()), html! {}).into_string();
    let title = &html[html.find("<title>").unwrap()..html.find("</title>").unwrap()];
    assert!(
        title.contains("Events · ") && title.ends_with(" · OpenLens"),
        "{title}"
    );
    assert_eq!(title.matches(" · ").count(), 2, "{title}");
    let html = layout("API tokens", Some(&demo()), html! {}).into_string();
    let title = &html[html.find("<title>").unwrap()..html.find("</title>").unwrap()];
    assert_eq!(title.matches(" · ").count(), 1, "{title}");
}

#[test]
fn the_phone_menu_names_every_section_without_a_script() {
    let html = layout("Events", Some(&demo()), html! {}).into_string();
    // #801: the logo in the top bar opens the drawer, a native popover.
    let bar = &html[html.find("<header class=\"topbar\"").unwrap()..];
    assert!(
        bar.find(r#"popovertarget="nav-drawer""#).unwrap() < bar.find("</header>").unwrap(),
        "{bar}"
    );
    let menu = &html[html.find(r#"id="nav-drawer" popover"#).unwrap()..];
    let menu = &menu[..menu.find("</header>").unwrap()];
    for g in NAV.iter() {
        assert!(menu.contains(&format!("{}</a>", g.label)), "{}", g.label);
    }
    assert!(menu.contains(r#"aria-current="page""#), "{menu}");
    assert!(menu.contains(r#"form="logout""#), "the account is in it");
    assert!(
        html.contains(r#"<form id="logout" method="post""#),
        "{html}"
    );
    // The only script is the Ctrl K palette's (#1028 B3): the drawer
    // opens and closes without one.
    assert!(!html.replace(crate::palette_tag(), "").contains("<script"));
}

/// #1028 B3: the phone's bar holds the logo, the title, Search and Menu,
/// each a 44 px button the browser opens without script: Menu the
/// drawer, Search the palette, both native popovers.
#[test]
fn the_phone_bar_opens_the_drawer_and_the_palette_as_popovers() {
    let html = layout("Events", Some(&demo()), html! {}).into_string();
    let bar = &html[html.find("<header class=\"topbar\"").unwrap()..];
    let bar = &bar[..bar.find("</header>").unwrap()];
    let logo = bar.find(r#"<a class="logo-btn" href="/""#).unwrap();
    let title = bar.find(r#"class="short-title">Events<"#).unwrap();
    let search = bar
        .find(
            r#"<button class="bar-btn" type="button" popovertarget="palette" aria-label="Search""#,
        )
        .unwrap();
    let menu = bar
        .find(
            r#"<button class="bar-btn" type="button" popovertarget="nav-drawer" aria-label="Menu""#,
        )
        .unwrap();
    assert!(logo < title && title < search && search < menu, "{bar}");
    // Both targets are popovers; the drawer comes right after its button.
    assert!(bar[menu..].contains(r#"id="nav-drawer" popover role="dialog""#));
    let palette = html
        .find(r#"<div class="palette" id="palette" popover role="dialog""#)
        .unwrap();
    // The palette is out of the shell, so a dialog's `inert` page never
    // swallows it, and it holds the Go to… form and the page's links.
    assert!(palette > html.find("</footer>").unwrap());
    let pal = &html[palette..];
    assert!(pal.contains(r#"action="/p/d/go""#) && pal.contains(r#"href="/p/d/events""#));
    assert_eq!(html.matches(crate::palette_tag()).count(), 1);
    // The sidebar's search entry: one word and the hidden shortcut hint.
    let side = &html[html.find(r#"<aside class="side""#).unwrap()..html.find("</aside>").unwrap()];
    assert!(
        side.contains(r#"placeholder="Search""#) && side.contains("Ctrl K"),
        "{side}"
    );
    // No project, no palette (Go to… looks names up in one) and no script.
    let bare = crate::message("Not found", "Nothing here.").into_string();
    assert!(
        !bare.contains("palette") && !bare.contains("<script"),
        "{bare}"
    );
}

/// On a phone the top bar is the only chrome (#801): a page with no
/// breadcrumb and no filters still renders it, marked empty so that
/// wider screens keep hiding it. Outside a project and signed out, as
/// in the sidebar, there is no menu to open: the logo leads home.
#[test]
fn every_page_has_a_top_bar_with_the_logo_on_a_phone() {
    let bare = layout("Welcome", None, html! {}).into_string();
    assert!(bare.contains(r#"class="topbar is-empty""#), "{bare}");
    assert!(bare.contains(r#"<a class="logo-btn" href="/""#), "{bare}");
    assert!(!bare.contains("nav-drawer"), "{bare}");
    assert!(bare.contains(r#"class="short-title">Welcome<"#), "{bare}");
    let full = layout("Events", Some(&demo()), html! {}).into_string();
    assert!(full.contains(r#"class="topbar""#), "{full}");
    assert!(full.contains(r#"popovertarget="nav-drawer""#), "{full}");
    assert!(!full.contains("is-empty"), "{full}");
}

#[test]
fn moved_pages_have_their_new_section_in_the_trail_the_tabs_and_the_sidebar() {
    let p = ProjectInfo {
        id: "d",
        name: "Demo",
        key: "k",
    };
    // #621: Timeline under Releases, Goals under Product, Revenue under People.
    for (title, section, first, path) in [
        ("Timeline", "Releases", "/releases", "/timeline"),
        ("Releases", "Releases", "/releases", "/releases"),
        ("Goals", "Product", "/features", "/goals"),
        ("Revenue", "People", "/audience", "/revenue"),
    ] {
        let c = Crumbs::of(title, Some(&p)).render().into_string();
        assert!(
            c.contains(&format!("href=\"/p/d{first}\">{section}<")),
            "{title}: {c}"
        );
        assert!(
            c.contains(&format!("aria-current=\"page\">{title}<")),
            "{title}"
        );
        let tabs = section_tabs(title, &p).into_string();
        assert!(
            tabs.contains(&format!("aria-label=\"{section}\"")),
            "{title}"
        );
        assert!(
            tabs.contains(&format!("href=\"/p/d{path}\" aria-current=\"page\"")),
            "{title}: {tabs}"
        );
        let html = layout(title, Some(&p), html! {}).into_string();
        assert!(
            html.contains(&format!("title=\"{section}\" aria-current=\"page\"")),
            "{title}"
        );
        // Sidebar, phone drawer (#801), breadcrumb and tabs.
        assert_eq!(html.matches("aria-current=\"page\"").count(), 4, "{title}");
    }
    let live = section_tabs("Live", &p).into_string();
    assert!(!live.contains("/timeline") && !live.contains("/releases"));
    assert!(!section_tabs("Churn", &p).into_string().contains("/goals"));
}

#[test]
fn the_user_menu_is_a_popover_that_holds_the_logout_form() {
    let html = layout("Events", Some(&demo()), html! {}).into_string();
    let button = html.find("popovertarget=\"me-menu\"").unwrap();
    let menu = html.find("id=\"me-menu\"").unwrap();
    assert!(button < menu);
    let open = html[..menu].rfind('<').unwrap();
    let tag = &html[open..menu + html[menu..].find('>').unwrap()];
    assert!(tag.contains(" popover"), "{tag}");
    let inside = &html[menu..menu + html[menu..].find("</div>").unwrap()];
    for part in ["action=\"/logout\"", "href=\"/me\"", "/me/appearance"] {
        assert!(inside.contains(part), "{part}");
    }
    // #897: the sidebar toggle is beside the account button, in view
    // without opening the menu.
    assert!(!inside.contains("/nav/"));
    let toggle = html.find("href=\"/nav/collapsed\"").unwrap();
    assert!(button < toggle && toggle < menu);
    assert_eq!(html.matches("action=\"/logout\"").count(), 1, "one way out");
    // Outside a project, no menu to open, but the fold links stay.
    let out = crate::message("Not found", "Nothing here.").into_string();
    assert!(!out.contains("popovertarget") && out.contains("/nav/collapsed"));
}

/// The opening tag of every element in `html` that Tab reaches, in document order.
fn tab_stops(html: &str) -> Vec<&str> {
    html.match_indices('<')
        .filter_map(|(i, _)| html[i..].find('>').map(|j| &html[i..=i + j]))
        .filter(|t| {
            let name = t[1..]
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or("");
            !t.contains("tabindex=\"-1\"")
                && !t.contains(" disabled")
                && !t.contains("type=\"hidden\"")
                && (t.contains("tabindex=")
                    || (name == "a" && t.contains(" href="))
                    || ["button", "input", "select", "textarea", "summary"].contains(&name))
        })
        .collect()
}

#[test]
fn the_first_tab_stop_skips_to_the_main_content() {
    let html = layout("Events", Some(&demo()), html! { p { "x" } }).into_string();
    let body = &html[html.find("<body").unwrap()..];
    let stops = tab_stops(body);
    // The sidebar alone holds many stops; the skip link comes before all of them.
    assert!(stops.len() > NAV.len(), "{stops:?}");
    let first = stops[0];
    assert!(first.contains("class=\"skip-link\""), "{first}");
    let target = first
        .split("href=\"#")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap();
    // The target exists once, is the main landmark, and takes focus
    // without becoming a Tab stop itself.
    let id = format!("id=\"{target}\"");
    assert_eq!(body.matches(&id).count(), 1);
    let at = body.find(&id).unwrap();
    let tag = &body[body[..at].rfind('<').unwrap()..at + body[at..].find('>').unwrap()];
    assert!(
        tag.starts_with("<main") && tag.contains("tabindex=\"-1\""),
        "{tag}"
    );
    // It comes after the sidebar, so the skip saves those stops.
    assert!(at > body.find("aria-label=\"Project\"").unwrap());
}

#[test]
fn pages_carry_no_inline_style_and_no_script() {
    let b = Board {
        total_events: 10,
        alerts: Some(openlens_engine::commands::alerts::Status {
            state: "down",
            since: Some(1_700_000_000),
            open: vec![("down".into(), 1_700_000_000, "HTTP 503".into())],
            maintenance: Vec::new(),
            failing_channels: Vec::new(),
            last_event: None,
            stopped_alerts: 0,
        }),
        setup: Some((1, 3)),
        ..Board::default()
    };
    let board = crate::board(&demo(), &b, &Filters::default(), "http://x", None, &[]).into_string();
    // The alerts and the setup are one status strip (#614).
    assert_eq!(board.matches(r#"class="card now""#).count(), 1);
    assert!(board.contains("class=\"topbar\"") && board.contains("aria-label=\"Breadcrumb\""));
    let pages = [
        board,
        layout("Heatmap", Some(&demo()), html! { p { "x" } }).into_string(),
        crate::message("Not found", "Nothing here.").into_string(),
        crate::login(true, true, true, false).into_string(),
    ];
    for html in pages {
        assert!(!html.contains("style="), "inline style");
        // Only the first-party enhancements: the Ctrl K palette (#1028 B3),
        // the filters and the toasts (B4), D-136.
        let rest = crate::palette_script::without_palette(&html);
        assert!(!rest.contains("<script"), "script");
    }
}

#[test]
fn an_open_confirmation_leaves_the_page_behind_it_inert() {
    let plain = layout(
        "Flags",
        Some(&demo()),
        html! { p { "<!--confirm-dialog-->" } },
    )
    .into_string();
    assert!(!plain.contains(" inert"), "escaped text opens nothing");
    let dialog = crate::detail::confirm_dialog(
        "Delete it?",
        html! { "Gone for good." },
        html! { form method="post" action="/x" { button type="submit" { "Delete" } } },
    );
    let html = layout(
        "Flags",
        Some(&demo()),
        html! { p { "Before" } (dialog) p { "After" } },
    )
    .into_string();
    let shell = html.find("<div class=\"shell\" inert>").unwrap();
    let open = html.find("<dialog").unwrap();
    let shell_end = html.rfind("</footer>").unwrap();
    assert!(open > shell_end, "the dialog is outside the inert shell");
    assert!(html.find("Before").unwrap() > shell && html.find("After").unwrap() < shell_end);
    assert_eq!(html.matches("<dialog").count(), 1);
}

/// #897: the account button shows the reader's name and its initial, and
/// says "Account" when the name is unknown.
#[test]
fn the_account_button_shows_the_name_and_its_initial() {
    let named = me_button(Some("philippe Arnaud")).into_string();
    assert!(named.contains("philippe Arnaud") && named.contains(">P</span>"));
    assert!(!named.contains("Settings, profile, log out"));
    let anon = me_button(None).into_string();
    assert!(anon.contains("Account") && !anon.contains("avatar initial"));
    // One line, nothing to cut off beside the collapse toggle.
    assert!(!anon.contains("<small>"));
    // A blank name is no name.
    assert_eq!(me_button(Some("  ")).into_string(), anon);
}

/// A project card says what the board's strip says first: down, in
/// maintenance, open incidents; nothing when there is no probe.
#[test]
fn a_project_card_shows_the_app_state_and_its_open_incidents() {
    let card = |app_state, incidents| {
        crate::team::projects(
            &[crate::ProjectSummary {
                id: "p1".into(),
                name: "Shop".into(),
                recent_events: 10,
                last_event: None,
                app_state,
                incidents,
            }],
            false,
            false,
            None,
        )
        .into_string()
    };
    let down = card("down", 2);
    assert!(down.contains(">Down<") && down.contains("2 open incidents"));
    assert!(card("up", 1).contains("1 open incident<"));
    assert!(!card("off", 0).contains("project-state"));
}
