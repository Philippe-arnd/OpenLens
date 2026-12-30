//! The phone menu (#801, #1305), opened by the Menu button at the end of the
//! top bar: on a phone the sidebar is gone, and this drawer holds the same
//! list. A native popover, so no script: its button, Esc and a tap outside
//! close it, the focus goes back to Menu, the browser exposes the button's
//! expanded state, and Tab goes from the button into the drawer. A link loads
//! another page, which closes it.

use maud::{Markup, html};

use crate::shell::{
    admin_entry, all_projects, nav_entry, profile_links, project_mark, sections, switch_links,
    viewer_is_signed,
};
use crate::{ProjectInfo, icon};

/// The Menu button and the drawer. Outside a project and signed out there is
/// no menu to open (as in the sidebar). Its "Log out" submits the account
/// menu's form, so the page keeps one way out.
pub(crate) fn drawer(
    title: &str,
    project: Option<&ProjectInfo<'_>>,
    current: Option<&str>,
) -> Markup {
    // Signed in with no project in the page (#843): the menu still holds
    // the projects and the account.
    if project.is_none() && !viewer_is_signed() {
        return html! {};
    }
    html! {
        button.bar-btn type="button" popovertarget="nav-drawer" aria-label="Menu" title="Menu" { (icon("menu")) }
        div.drawer.me-menu #nav-drawer popover role="dialog" aria-label="Menu" {
            button.btn.drawer-x type="button" popovertarget="nav-drawer" popovertargetaction="hide" aria-label="Close the menu" { (icon("close")) }
            a.brand href="/" { span.blob aria-hidden="true" {} "OpenLens" }
            @if let Some(p) = project {
                details.switch-list {
                    summary.switch {
                        (project_mark(p))
                        span.label { span.sr-only { "Switch project, now " } (p.name) }
                        span.chev aria-hidden="true" { (icon("chev")) }
                    }
                    (switch_links(p, title))
                }
                button type="button" popovertarget="palette" { (icon("search")) "Search" }
                nav aria-label="Project menu" {
                    @for g in sections().0 { (nav_entry(p, g, current)) }
                }
            } @else {
                nav aria-label="Projects menu" { (all_projects(title)) }
            }
            nav.drawer-foot aria-label="Settings and account" {
                @if let (Some(p), Some(g)) = (project, sections().1) { (nav_entry(p, g, current)) }
                (admin_entry(title))
                (profile_links(title))
                button type="submit" form="logout" { (icon("logout")) "Log out" }
            }
        }
    }
}
