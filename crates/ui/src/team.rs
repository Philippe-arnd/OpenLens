//! Projects.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;

/// One project in the switcher.
pub struct ProjectSummary {
    /// Project id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Events in the last 7 days, all environments.
    pub recent_events: i64,
    /// Latest event (UTC), if any.
    pub last_event: Option<String>,
    /// The app's state from its probe (#614): `up`, `down`,
    /// `maintenance`, `unknown` or `off` (no address).
    pub app_state: &'static str,
    /// Open incidents.
    pub incidents: usize,
}

/// All projects, busiest first.
/// `setup`: *Get started* while it is not done, for admins (#777).
/// *New project* opens *Connect an app* (#857): the same form, result
/// and next page as onboarding, for admins and App maintainers
/// (`can_create`, #860), whose new project joins theirs.
pub fn projects(
    list: &[ProjectSummary],
    admin: bool,
    can_create: bool,
    setup: Option<&openlens_engine::commands::setup::Status>,
) -> Markup {
    layout(
        "Projects",
        None,
        html! {
            div.heading {
                div { h1 { "Projects" } p.muted { "One per app. Pick one to open its Focus board." } }
                @if admin { a.btn href="/settings" { (icon("gear")) "Administration" } }
            }
            @if let Some(s) = setup { (crate::get_started_line(s)) }
            @if can_create {
                div.actions.new-project {
                    a.btn.primary href="/setup/app" { (icon("plus")) "New project" }
                    span.muted.small { "Agents: " code { "openlens-cli init --name <app>" } }
                }
            }
            ul.project-list {
                @for p in list {
                    li {
                        a.card href={ "/p/" (p.id) } {
                            h2.violet { img.picon src={ "/p/" (p.id) "/icon" } alt="" width="24" height="24"; (p.name) }
                            @if p.recent_events > 0 {
                                p { strong { (compact(p.recent_events)) } " events in the last 7 days" }
                            } @else {
                                p.muted { "No events in the last 7 days" }
                            }
                            @if let Some(t) = &p.last_event { p.muted.small { "Last event " (t.get(..16).unwrap_or(t)) " UTC" } }
                            // What the Focus board's strip says first, from
                            // the metadata only (no query): is it up, is
                            // anything open.
                            @let (tone, word) = match p.app_state {
                                "up" => ("good", "Up"),
                                "down" => ("bad", "Down"),
                                "maintenance" => ("warn", "Maintenance"),
                                _ => ("muted", ""),
                            };
                            @if !word.is_empty() || p.incidents > 0 {
                                p.project-state {
                                    @if !word.is_empty() { span class={ "tag tone-" (tone) } { (word) } }
                                    @if p.incidents > 0 {
                                        span.tag.tone-bad { (p.incidents) (if p.incidents == 1 { " open incident" } else { " open incidents" }) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        },
    )
}
