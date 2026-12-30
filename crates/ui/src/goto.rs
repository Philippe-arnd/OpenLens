//! Search and do (#541, #1306): the Ctrl K palette, and the page
//! `/p/<id>/go` that lists the same places without a script, or what a name
//! matched. Two groups: *Go to* (the pages of the menu ([`NAV`]), the latest
//! release, the other projects) and *Do* (the actions with a dialog or a
//! form). The project's features and people are looked up by the
//! `goto.lookup` engine command when the form is sent.

use maud::{Markup, html};

use openlens_engine::commands::goto::MAX_QUERY as GOTO_MAX;

use crate::shell::{INSTANCE_TABS, viewer_is_admin, viewer_projects};
use crate::{NAV, ProjectInfo, icon, layout, page_header};

/// The most projects the list carries.
const PROJECTS_MAX: usize = 100;

/// A page of the project that the menu leads to.
struct Page {
    label: &'static str,
    /// Under `/p/<id>`.
    path: &'static str,
    /// Its section, none for a section itself.
    section: Option<&'static str>,
    icon: &'static str,
}

/// Every section and tab name of the menu, once each (the first path
/// wins), sections before their tabs, then the pages no menu names.
fn places() -> Vec<Page> {
    let mut out: Vec<Page> = Vec::new();
    let mut add = |page: Page| {
        if !out.iter().any(|p| p.label.eq_ignore_ascii_case(page.label)) {
            out.push(page);
        }
    };
    for g in NAV {
        if let Some(&(path, _, _)) = g.tabs.first() {
            add(Page {
                label: g.label,
                path,
                section: None,
                icon: g.icon,
            });
        }
        for &(path, label, _) in g.tabs {
            add(Page {
                label,
                path,
                section: Some(g.label),
                icon: g.icon,
            });
        }
    }
    add(Page {
        label: "Feature map",
        path: "/map",
        section: Some("Product"),
        icon: "layers",
    });
    add(Page {
        label: "Break down",
        path: "/breakdown?by=role",
        section: Some("Behaviour"),
        icon: "events",
    });
    add(Page {
        label: "All visitors",
        path: "/audience/visitors",
        section: Some("People"),
        icon: "people",
    });
    add(Page {
        label: "Accounts",
        path: "/accounts",
        section: Some("People"),
        icon: "people",
    });
    add(Page {
        label: "Lifecycle",
        path: "/acquisition?view=lifecycle",
        section: Some("People"),
        icon: "people",
    });
    out
}

/// Other words that find a page, such as the name it had: (path, words).
const ALIASES: &[(&str, &[&str])] = &[
    ("", &["focus board", "dashboard", "board"]),
    ("/actions", &["tickets"]),
    ("/breakdown?by=role", &["breakdown"]),
    ("/acquisition?view=lifecycle", &["activation", "every step"]),
    ("/accounts", &["companies", "customers", "teams"]),
    ("/audience/visitors", &["countries", "devices", "languages"]),
];

fn aliases(path: &str) -> &'static [&'static str] {
    ALIASES
        .iter()
        .find(|(p, _)| *p == path)
        .map_or(&[][..], |(_, words)| *words)
}

/// A place Go to… can open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GotoPlace {
    /// What it is called.
    pub label: String,
    /// Where it is (a path on this server).
    pub href: String,
    /// `Section`, `Feature` or `Person`.
    pub kind: &'static str,
}

/// The sections of project `id` that `q` names (ignoring case and the
/// spaces around it), by their name or by another word for them, then the
/// ones whose name contains it.
pub fn goto_sections(id: &str, q: &str) -> (Vec<GotoPlace>, Vec<GotoPlace>) {
    let q = q.trim().to_lowercase();
    let (mut exact, mut partial) = (Vec::new(), Vec::new());
    if q.is_empty() {
        return (exact, partial);
    }
    for page in places() {
        let place = GotoPlace {
            label: page.label.to_owned(),
            href: format!("/p/{id}{}", page.path),
            kind: "Section",
        };
        let name = page.label.to_lowercase();
        if name == q || aliases(page.path).contains(&q.as_str()) {
            // The section and its first tab are one page.
            if !exact.iter().any(|p: &GotoPlace| p.href == place.href) {
                exact.push(place);
            }
        } else if name.contains(&q) {
            partial.push(place);
        }
    }
    (exact, partial)
}

/// The sidebar's Search: a link to the page that lists the places, which the
/// palette's script opens as the palette instead. The Ctrl K hint is
/// rendered hidden and shown by that script, the only thing that makes it
/// true.
pub(crate) fn search_link(p: &ProjectInfo<'_>) -> Markup {
    html! {
        a.search-link href={ "/p/" (p.id) "/go" } title="Search" {
            (icon("search")) span.label { "Search" }
            kbd.kbd-hint hidden aria-hidden="true" { "Ctrl K" }
        }
    }
}

/// An action: what, the page and the element of it that `#id` names, and
/// where that is.
type Action = (&'static str, &'static str, &'static str);

/// Actions anyone in a project can take. Each link opens the page that holds
/// the dialog, and the dialog script opens the dialog the `#id` names;
/// without script the page is one click from it. Only actions whose dialog
/// the reader is sure to find are listed.
const PROJECT_ACTIONS: &[Action] = &[(
    "Add a note to the timeline",
    "/timeline#add-note",
    "Timeline",
)];

/// The project actions only admins can take: their dialogs are rendered
/// for admins only. Set an objective also needs a goal to group, which
/// the layout cannot know; an admin without one lands on Goals, where
/// setting a goal comes first.
const PROJECT_ADMIN_ACTIONS: &[Action] = &[
    ("Set a goal", "/goals#set-goal", "Goals"),
    ("Set an objective", "/goals#set-objective", "Goals"),
    ("Set an availability target", "/uptime#set-target", "Uptime"),
    (
        "Plan a maintenance window",
        "/uptime#plan-maintenance",
        "Uptime",
    ),
];

/// Those whose form, or whose explanation, is in the page: `#id` is its
/// place there.
const PROJECT_ADMIN_PLACES: &[Action] = &[(
    "Record a release",
    "/settings/install#deploy-hook",
    "Install",
)];

/// The actions only admins can take, on the instance's pages.
const ADMIN_ACTIONS: &[Action] = &[
    ("Invite someone", "/users#invite", "Team"),
    (
        "Add an alert channel",
        "/settings/alerts#add-channel",
        "Administration",
    ),
    (
        "Create an API token",
        "/settings/tokens#create-token",
        "Administration",
    ),
];

/// One line: an icon, the name and where it is. `words` are other words that
/// find it, for the script.
fn line(glyph: &str, href: &str, label: &str, hint: &str, words: &str) -> Markup {
    html! {
        li { a href=(href) data-words=[(!words.is_empty()).then_some(words)] {
            (icon(glyph)) span.label { (label) } " " small.muted { (hint) }
        } }
    }
}

/// The two groups, their headings named after `id`. Everything in them is
/// what this reader may open or do.
fn groups(p: &ProjectInfo<'_>, admin: bool, id: &str) -> Markup {
    let own = |path: &str| format!("/p/{}{path}", p.id);
    let group = |n: &str, name: &str, lines: Markup| {
        let h = format!("{id}-{n}");
        html! {
            div.palette-group aria-labelledby=(h) role="group" {
                div.palette-h id=(h) { (name) }
                ul { (lines) }
            }
        }
    };
    html! {
        (group("go", "Go to", html! {
            @for page in places() {
                (line(page.icon, &own(page.path), page.label, page.section.unwrap_or(p.name), &aliases(page.path).join(" ")))
            }
            @if let Some(release) = latest_release(p.id) {
                (line("release", &crate::releases::link(p.id, &release), &format!("Release {release}"), "Releases", ""))
            }
            @for other in viewer_projects().iter().filter(|o| o.id != p.id).take(PROJECTS_MAX) {
                (line("grid", &format!("/p/{}", other.id), &other.name, "Switch project", ""))
            }
            (line("grid", "/projects", "Projects", "All projects", ""))
            @if admin {
                @for (path, label, _) in INSTANCE_TABS {
                    (line("admin", path, label, "Administration", ""))
                }
            }
            (line("users", "/me", "My profile", "Account", ""))
        }))
        (group("do", "Do", html! {
            @for (label, path, at) in PROJECT_ACTIONS { (line("plus", &own(path), label, at, "")) }
            @if admin {
                @for (label, path, at) in PROJECT_ADMIN_PLACES.iter().chain(PROJECT_ADMIN_ACTIONS) {
                    (line("plus", &own(path), label, at, ""))
                }
                @for (label, path, at) in ADMIN_ACTIONS { (line("plus", path, label, at, "")) }
            }
        }))
    }
}

static LATEST: std::sync::OnceLock<fn(&str) -> Option<String>> = std::sync::OnceLock::new();

/// Where the palette reads the newest production release of a project: the
/// last one known, never one looked for on purpose. Set once.
pub fn set_latest_release_source(source: fn(&str) -> Option<String>) {
    let _ = LATEST.set(source);
}

fn latest_release(project: &str) -> Option<String> {
    LATEST.get().and_then(|f| f(project))
}

/// The Ctrl K / ⌘K palette (#1028 B3, #1306): a native popover with the
/// form of `/p/<id>/go` and the lines it can open, all rendered here. The
/// phone's Search button opens it without script; `palette.js` adds the
/// shortcut, filtering and the arrow keys over these lines (it renders no
/// data of its own), and shows what only it makes true.
pub(crate) fn palette(p: &ProjectInfo<'_>, admin: bool) -> Markup {
    html! {
        div.palette #palette popover role="dialog" aria-label="Search" {
            form method="get" action={ "/p/" (p.id) "/go" } role="search" {
                (icon("search"))
                label.sr-only for="palette-q" { "Search pages, actions and projects, or type a feature or a person" }
                input #palette-q type="search" name="q" maxlength=(GOTO_MAX) placeholder="Search pages, actions, projects" autocomplete="off";
                button.btn.ghost type="button" popovertarget="palette" popovertargetaction="hide" aria-label="Close" { (icon("close")) }
            }
            div #palette-list aria-label="Pages and actions" role="group" { (groups(p, admin, "palette")) }
            div role="status" {
                p.muted #palette-none hidden { (NOTHING) " Enter looks for a feature or a person with this name." }
            }
            div.palette-help hidden aria-hidden="true" { span { "↑ ↓ to move" } span { "Enter to open" } }
        }
    }
}

/// What an empty answer says.
const NOTHING: &str = "Nothing matches. Try a page name, like “errors”.";

/// The form of the page `/p/<id>/go`.
fn go_form(p: &ProjectInfo<'_>, q: &str) -> Markup {
    html! {
        form.go-form method="get" action={ "/p/" (p.id) "/go" } role="search" {
            label.sr-only for="go-q" { "A page, a feature or a person" }
            input #go-q type="search" name="q" value=(q) maxlength=(GOTO_MAX) placeholder="A page, a feature or a person" autocomplete="off";
            button.btn type="submit" { "Search" }
        }
    }
}

/// `/p/<id>/go` with nothing typed: every place and action of the palette.
pub fn goto_all(p: &ProjectInfo<'_>) -> Markup {
    layout(
        "Go to",
        Some(p),
        html! {
            (page_header("Go to…", html! {}, html! {}))
            (go_form(p, ""))
            div.card.palette-list { (groups(p, viewer_is_admin(), "go")) }
        },
    )
}

/// What `q` matched: several places, close ones, or nothing. `exact` says
/// whether `places` are exact matches (several of them) or only close ones.
pub fn goto_results(p: &ProjectInfo<'_>, q: &str, places: &[GotoPlace], exact: bool) -> Markup {
    layout(
        "Go to",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Go to…" }
                @if places.is_empty() {
                    p { "Nothing matches “" (q) "”. Try a page name, like “errors”." }
                } @else if exact {
                    p.muted { "Several places are called “" (q) "”. Pick one:" }
                } @else {
                    p.muted { "Nothing is called “" (q) "” exactly. Close names:" }
                }
            } }
            (go_form(p, q))
            @if !places.is_empty() {
                ul.goto-results {
                    @for place in places {
                        li { a href=(place.href) { (place.label) } " " span.muted.small { (place.kind) } }
                    }
                }
            }
            p { a href={ "/p/" (p.id) "/go" } { "All pages and actions" } }
        },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn demo() -> ProjectInfo<'static> {
        ProjectInfo {
            id: "app",
            name: "App",
            key: "k",
        }
    }

    /// The line of the list that opens `href`.
    fn line_to(html: &str, href: &str) -> Option<String> {
        let at = html.find(&format!("<a href=\"{href}\""))?;
        let line = &html[at..];
        Some(line[..line.find("</a>")?].to_owned())
    }

    /// #1028 B3: the palette's data is links already in the page, every
    /// section and tab among them, each with an icon and where it is; the
    /// admins' actions only for admins; without script its form still looks
    /// a name up.
    #[test]
    fn the_palette_lists_every_place_and_the_actions_as_links() {
        let html = palette(&demo(), false).into_string();
        assert!(html.contains(r#"id="palette" popover"#), "{html}");
        assert!(html.contains(r#"<form method="get" action="/p/app/go""#));
        let list = &html[html.find(r#"id="palette-list""#).unwrap()..];
        for page in places() {
            let line = line_to(list, &format!("/p/app{}", page.path)).unwrap();
            assert!(line.contains("<svg"), "{line}");
            assert!(line.contains(page.section.unwrap_or("App")), "{line}");
        }
        let (go, act) = list.split_at(list.find("id=\"palette-do\"").unwrap());
        assert!(line_to(act, "/p/app/timeline#add-note").is_some());
        assert!(line_to(go, "/p/app/timeline#add-note").is_none());
        // A viewer is offered no action whose dialog only admins get, and no
        // page of the administration.
        let admins = PROJECT_ADMIN_ACTIONS
            .iter()
            .chain(PROJECT_ADMIN_PLACES)
            .chain(ADMIN_ACTIONS)
            .map(|a| a.1)
            .chain(INSTANCE_TABS.iter().map(|t| t.0));
        let has = |html: &str, path: &str| {
            line_to(html, path).is_some() || line_to(html, &format!("/p/app{path}")).is_some()
        };
        let admin = palette(&demo(), true).into_string();
        for path in admins {
            // The project has an *Alerts* page of its own.
            if path != "/settings/alerts" {
                assert!(!has(list, path), "{path}: {list}");
            }
            assert!(has(&admin, path), "{path}: {admin}");
        }
        // What only the script makes true is hidden until it shows it.
        let link = search_link(&demo()).into_string();
        assert!(link.contains(r#"<a class="search-link" href="/p/app/go""#));
        assert!(link.contains(r#"<kbd class="kbd-hint" hidden"#), "{link}");
        assert!(html.contains(r#"class="palette-help" hidden"#), "{html}");
    }

    /// The page behind the Search link holds the same lines as the palette.
    #[test]
    fn the_page_without_a_script_lists_the_same_places() {
        let page = goto_all(&demo()).into_string();
        let main = &page[page.find("<main").unwrap()..page.find("</main>").unwrap()];
        for place in places() {
            assert!(
                line_to(main, &format!("/p/app{}", place.path)).is_some(),
                "{}",
                place.label
            );
        }
        assert!(main.contains(r#"action="/p/app/go""#), "{main}");
    }

    /// Every action names a dialog that exists, so the `#id` opens it, or a
    /// place of the page.
    #[test]
    fn every_palette_action_names_an_existing_dialog() {
        let src = [
            include_str!("goals/dialog.rs"),
            include_str!("goals/objectives.rs"),
            include_str!("project_settings/deploy_hook.rs"),
            include_str!("timeline_page.rs"),
            include_str!("slo.rs"),
            include_str!("maintenance.rs"),
            include_str!("team.rs"),
            include_str!("users_page.rs"),
            include_str!("admin_storage.rs"),
            include_str!("admin_tokens.rs"),
            include_str!("alert_channels.rs"),
        ]
        .concat();
        for (_, path, _) in PROJECT_ACTIONS
            .iter()
            .chain(PROJECT_ADMIN_ACTIONS)
            .chain(ADMIN_ACTIONS)
        {
            let id = path.split('#').nth(1).unwrap_or_default();
            assert!(src.contains(&format!("id: \"{id}\"")), "{path}");
        }
        for (_, path, _) in PROJECT_ADMIN_PLACES {
            let id = path.split('#').nth(1).unwrap_or_default();
            assert!(src.contains(&format!("id=\"{id}\"")), "{path}");
        }
    }

    #[test]
    fn a_section_or_tab_name_is_found_whatever_its_case() {
        let (exact, _) = goto_sections("app", "  ERRORS ");
        assert_eq!(exact.len(), 1);
        assert!(exact[0].href.ends_with("/errors"));
        // By the name it had, too.
        for (old, path) in [
            ("feature map", "/p/app/map"),
            ("Focus board", "/p/app"),
            ("dashboard", "/p/app"),
            ("tickets", "/p/app/actions"),
            ("break down", "/p/app/breakdown?by=role"),
        ] {
            let (exact, _) = goto_sections("app", old);
            assert_eq!(exact.len(), 1, "{old}");
            assert_eq!(exact[0].href, path, "{old}");
        }
        let (exact, partial) = goto_sections("app", "feat");
        assert!(exact.is_empty());
        assert!(partial.len() > 1, "Feature flow and Features");
    }
}
