//! Go to… (#541): the sidebar field that opens a section, a feature or a
//! person by name, and the page that lists what a name matched. The
//! section names are the sidebar's own ([`NAV`]); the project's features
//! and people are looked up by the `goto.lookup` engine command.

use maud::{Markup, html};

use openlens_engine::commands::goto::MAX_QUERY as GOTO_MAX;

use crate::{NAV, ProjectInfo, layout};

/// The most options the field's suggestion list carries.
const LIST_MAX: usize = 50;

/// Every section and tab name of the sidebar, once each (the first path
/// wins), sections before their tabs: (name, path under `/p/<id>`).
fn places() -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    let mut add = |label: &'static str, path: &'static str| {
        if !out.iter().any(|(l, _)| l.eq_ignore_ascii_case(label)) {
            out.push((label, path));
        }
    };
    for g in NAV {
        if let Some((first, _, _)) = g.tabs.first() {
            add(g.label, first);
        }
        for (path, label, _) in g.tabs {
            add(label, path);
        }
    }
    out
}

/// Other words for a page, such as the name it had: (word, path).
const ALIASES: &[(&str, &str)] = &[("focus board", ""), ("feature map", "/features")];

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
/// spaces around it), then the ones whose name contains it.
pub fn goto_sections(id: &str, q: &str) -> (Vec<GotoPlace>, Vec<GotoPlace>) {
    let q = q.trim().to_lowercase();
    let (mut exact, mut partial) = (Vec::new(), Vec::new());
    if q.is_empty() {
        return (exact, partial);
    }
    for (label, path) in places() {
        let place = GotoPlace {
            label: label.to_owned(),
            href: format!("/p/{id}{path}"),
            kind: "Section",
        };
        let name = label.to_lowercase();
        if name == q {
            exact.push(place);
        } else if name.contains(&q) {
            partial.push(place);
        }
    }
    if exact.is_empty()
        && let Some((_, path)) = ALIASES.iter().find(|(word, _)| *word == q)
        && let Some((label, _)) = places().into_iter().find(|(_, p)| p == path)
    {
        exact.push(GotoPlace {
            label: label.to_owned(),
            href: format!("/p/{id}{path}"),
            kind: "Section",
        });
    }
    (exact, partial)
}

/// The sidebar's field: a plain GET form, its suggestions rendered by the
/// server. Only the section names are suggested: the layout has no feature
/// map at hand, and reading one for every page would cost every page a
/// lookup (features are still found when typed, by the route). It reads
/// "Search" on one line (#1028 B3); the Ctrl K hint is rendered hidden and
/// shown by the palette's script, the only thing that makes it true.
pub(crate) fn goto_form(p: &ProjectInfo<'_>) -> Markup {
    html! {
        form.goto method="get" action={ "/p/" (p.id) "/go" } role="search" {
            label.sr-only for="goto-q" { "Search: go to a section, feature or person" }
            input #goto-q type="search" name="q" list="goto-list" maxlength=(GOTO_MAX) placeholder="Search" autocomplete="off";
            kbd.kbd-hint hidden aria-hidden="true" { "Ctrl K" }
            datalist #goto-list {
                @for (label, _) in places().into_iter().take(LIST_MAX) {
                    option value=(label) {}
                }
            }
        }
    }
}

/// Actions anyone in a project can take: (what, page and dialog id).
/// Each link opens the page that holds the dialog, and the dialog script
/// opens the dialog the `#id` names; without script the page is one click
/// from it. Only actions whose dialog the reader is sure to find are
/// listed.
const PROJECT_ACTIONS: &[(&str, &str)] = &[("Add a note to the timeline", "/timeline#add-note")];

/// The project actions only admins can take: their dialogs are rendered
/// for admins only. Set an objective also needs a goal to group, which
/// the layout cannot know; an admin without one lands on Goals, where
/// setting a goal comes first.
const PROJECT_ADMIN_ACTIONS: &[(&str, &str)] = &[
    ("Set an objective", "/goals#set-objective"),
    ("Set an availability target", "/uptime#set-target"),
    ("Plan a maintenance window", "/uptime#plan-maintenance"),
];

/// The actions only admins can take, on the instance's pages.
const ADMIN_ACTIONS: &[(&str, &str)] = &[
    ("Invite someone", "/users#invite"),
    ("Create an API token", "/settings/tokens#create-token"),
    ("Add an alert channel", "/settings/alerts#add-channel"),
];

/// The Ctrl K / ⌘K palette (#1028 B3): a native popover with the Go to…
/// form and the links it can open, all rendered here: every section and
/// tab, the projects, and the actions. The phone's Search button opens it
/// without script; `palette.js` adds the shortcut, filtering and the arrow
/// keys over these links (it renders no data of its own).
pub(crate) fn palette(p: &ProjectInfo<'_>, admin: bool) -> Markup {
    let kind = |k: &'static str| html! { " " small.muted { (k) } };
    html! {
        div.palette #palette popover role="dialog" aria-label="Search" {
            form method="get" action={ "/p/" (p.id) "/go" } role="search" {
                label.sr-only for="palette-q" { "Search pages and actions, or type a feature or a person" }
                input #palette-q type="search" name="q" maxlength=(GOTO_MAX) placeholder="Search pages, actions, features, people…" autocomplete="off";
            }
            ul #palette-list aria-label="Pages and actions" {
                @for (label, path) in places() {
                    li { a href={ "/p/" (p.id) (path) } { (label) (kind("Page")) } }
                }
                li { a href="/projects" { "Projects" (kind("Page")) } }
                li { a href="/me" { "My profile" (kind("Page")) } }
                @for (label, path) in PROJECT_ACTIONS {
                    li { a href={ "/p/" (p.id) (path) } { (label) (kind("Action")) } }
                }
                @if admin {
                    @for (label, path) in PROJECT_ADMIN_ACTIONS {
                        li { a href={ "/p/" (p.id) (path) } { (label) (kind("Action")) } }
                    }
                    @for (label, path) in ADMIN_ACTIONS {
                        li { a href=(path) { (label) (kind("Action")) } }
                    }
                }
            }
        }
    }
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
                    p { "Nothing matches “" (q) "”." }
                } @else if exact {
                    p.muted { "Several places are called “" (q) "”. Pick one:" }
                } @else {
                    p.muted { "Nothing is called “" (q) "” exactly. Close names:" }
                }
            } }
            @if !places.is_empty() {
                ul.goto-results {
                    @for place in places {
                        li { a href=(place.href) { (place.label) } " " span.muted.small { (place.kind) } }
                    }
                }
            }
            p { a href={ "/p/" (p.id) } { "Back to the board" } }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> ProjectInfo<'static> {
        ProjectInfo {
            id: "app",
            name: "App",
            key: "k",
        }
    }

    /// #1028 B3: the palette's data is links already in the page, every
    /// section and tab among them; the admins' actions only for admins;
    /// without script its form still looks a name up.
    #[test]
    fn the_palette_lists_every_place_and_the_actions_as_links() {
        let html = palette(&demo(), false).into_string();
        assert!(html.contains(r#"id="palette" popover"#), "{html}");
        assert!(html.contains(r#"<form method="get" action="/p/app/go""#));
        let list = &html[html.find(r#"id="palette-list""#).unwrap_or(0)..];
        for (label, path) in places() {
            assert!(
                list.contains(&format!(r#"href="/p/app{path}">{label} "#)),
                "{label}"
            );
        }
        assert!(list.contains(r#"href="/p/app/timeline#add-note""#));
        // A viewer is offered no action whose dialog only admins get.
        for (_, path) in PROJECT_ADMIN_ACTIONS.iter().chain(ADMIN_ACTIONS) {
            assert!(!list.contains(&format!("{path}\"")), "{path}: {list}");
        }
        let admin = palette(&demo(), true).into_string();
        assert!(admin.contains(r#"href="/users#invite">Invite someone"#));
        assert!(admin.contains(r#"href="/p/app/goals#set-objective">Set an objective"#));
        // The shortcut hint is hidden until the script shows it.
        let form = goto_form(&demo()).into_string();
        assert!(form.contains(r#"<kbd class="kbd-hint" hidden"#), "{form}");
        assert!(form.contains(r#"placeholder="Search""#), "{form}");
    }

    /// Every action names a dialog that exists, so the `#id` opens it.
    #[test]
    fn every_palette_action_names_an_existing_dialog() {
        let src = [
            include_str!("goals.rs"),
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
        for (_, path) in PROJECT_ACTIONS
            .iter()
            .chain(PROJECT_ADMIN_ACTIONS)
            .chain(ADMIN_ACTIONS)
        {
            let id = path.split('#').nth(1).unwrap_or_default();
            assert!(src.contains(&format!("id: \"{id}\"")), "{path}");
        }
    }

    #[test]
    fn a_section_or_tab_name_is_found_whatever_its_case() {
        let (exact, _) = goto_sections("app", "  ERRORS ");
        assert_eq!(exact.len(), 1);
        assert!(exact[0].href.ends_with("/errors"));
        let (exact, _) = goto_sections("app", "feature map");
        assert!(exact.iter().any(|p| p.href.ends_with("/features")));
        let (exact, partial) = goto_sections("app", "feat");
        assert!(exact.is_empty());
        assert!(partial.len() > 1, "Feature flow and Features");
    }
}
