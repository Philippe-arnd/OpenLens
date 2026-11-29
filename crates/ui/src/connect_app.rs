//! *Connect an app* (#841, step 3 of *Get started*): the person names the
//! app and gives its addresses, each with its environment, before the
//! agent does anything. The server creates the project, sets the app
//! address and the host rules, then shows the prompt for that project and
//! a button to say it was sent to the agent. No JavaScript: "Add an
//! address" reloads the form with one more row.

use crate::*;

/// The environments an address may be given on this form, production
/// first (the app address); the others become host rules.
pub const APP_ENVIRONMENTS: [&str; 4] = ["production", "staging", "preview", "development"];

/// Address rows the form shows at first.
pub const FIRST_ROWS: usize = 2;
/// Address rows the form shows at most.
pub const MAX_ROWS: usize = 8;

/// What the *Connect an app* form shows.
#[derive(Debug, Default)]
pub struct ConnectApp<'a> {
    /// Rows of addresses (between [`FIRST_ROWS`] and [`MAX_ROWS`]).
    pub rows: usize,
    /// The name typed, kept when the form comes back.
    pub name: &'a str,
    /// The addresses typed with their environment, kept likewise.
    pub hosts: &'a [(String, String)],
    /// The zone a new project starts in (the person's, else UTC).
    pub zone: &'a str,
    /// What is wrong with what was sent.
    pub error: Option<&'a str>,
}

fn env_select(i: usize, current: &str) -> Markup {
    html! {
        select name={ "env" (i) } aria-label={ "Environment of address " (i + 1) } {
            @for e in APP_ENVIRONMENTS {
                option value=(e) selected[e == current] { (e) }
            }
        }
    }
}

/// `/setup/app`: the form.
pub fn connect_app_page(v: &ConnectApp<'_>) -> Markup {
    let rows = v.rows.clamp(FIRST_ROWS, MAX_ROWS);
    layout(
        "Connect an app",
        None,
        html! {
            div.heading { div {
                h1 { (icon("globe")) "Connect an app" }
                p.muted { "Name the app and say where it runs. OpenLens creates its project with these addresses, then gives you the prompt for your coding agent." }
            } }
            @if let Some(e) = v.error { p.alert role="alert" { (e) } }
            form.card.wide.form-card method="post" action="/setup/app" aria-labelledby="connect-app-h" {
                div.section-head { h2 #connect-app-h { "The app" } }
                div.form-grid {
                    label.field { "Name"
                        input type="text" name="name" required maxlength="80" value=(v.name) placeholder="My app";
                        small { "As your team calls it. One project per app." }
                    }
                    label.field { "Time zone" (crate::components::zone_select("timezone", v.zone, None))
                        small { "Days and weeks of every number start in it." }
                    }
                }
                div.section-head { h2 { "Its addresses" } }
                p.small { "Where people open the app, starting with https://. The production address becomes the app's address; the others tell OpenLens which events are staging, preview or development, so they count in no production number." }
                div.app-hosts {
                    @for i in 0..rows {
                        @let (url, env) = v.hosts.get(i).map_or(("", if i == 0 { "production" } else { "staging" }), |(u, e)| (u.as_str(), e.as_str()));
                        div.app-host {
                            label.field { span.sr-only { "Address " (i + 1) }
                                input type="url" name={ "url" (i) } maxlength="300" value=(url) placeholder=(if i == 0 { "https://app.example.com" } else { "https://staging.example.com" }) required[i == 0];
                            }
                            (env_select(i, env))
                        }
                    }
                    input type="hidden" name="rows" value=(rows);
                }
                @if rows < MAX_ROWS {
                    button.btn.sm.ghost type="submit" name="more" value="1" formnovalidate { (icon("plus")) "Add an address" }
                }
                (crate::project_settings::form_foot("Create the project", html! { "Then copy the prompt for your coding agent." }))
            }
        },
    )
}

/// What the page after the form shows.
#[derive(Debug)]
pub struct AppPrompt<'a> {
    /// The project just made: id, name and capture key.
    pub id: &'a str,
    /// Its name.
    pub name: &'a str,
    /// Its capture key.
    pub key: &'a str,
    /// The prompt naming it ([`project_prompt`]).
    pub prompt: &'a str,
}

/// `/p/{id}/setup/prompt`: the prompt for the project, and "I sent it".
pub fn app_prompt_page(v: &AppPrompt<'_>) -> Markup {
    let p = ProjectInfo {
        id: v.id,
        name: v.name,
        key: v.key,
    };
    let id = url_enc(v.id);
    layout(
        "Connect an app",
        Some(&p),
        html! {
            div.heading { div {
                h1 { (icon("code")) "Give this to your coding agent" }
                p.muted { "The project " b { (v.name) } " is ready with its addresses. Your agent adds the SDK, the roles, the feature map and the release step; you follow it on Setup progress." }
            } }
            section.card.wide aria-labelledby="app-prompt-h" {
                h2 #app-prompt-h { "The prompt" }
                p.small { "Paste it into the coding agent you connected (its OpenLens MCP server already holds its token)." }
                pre.snippet #app-prompt aria-label="The prompt for your coding agent" { code { (v.prompt) } }
                (crate::copy_button::button("app-prompt"))
                (crate::copy_button::script())
                p.small.muted { "Click the prompt to select all of it, then copy it (Ctrl+C, or ⌘C on a Mac)." }
                form.actions method="post" action={ "/p/" (id) "/setup/handed" } {
                    button.btn.primary type="submit" { (icon("task")) "I sent it to my agent" }
                    a.btn href="/setup/agent" { "My agent is not connected yet" }
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_form_keeps_what_was_typed_and_grows_by_one_row() {
        let hosts = [(
            "https://shop.example.com".to_owned(),
            "production".to_owned(),
        )];
        let v = ConnectApp {
            rows: 3,
            name: "Shop",
            hosts: &hosts,
            zone: "Europe/Paris",
            error: Some("The second address must start with https://."),
        };
        let html = connect_app_page(&v).into_string();
        assert!(html.contains("action=\"/setup/app\""));
        assert!(
            html.contains("value=\"Shop\"") && html.contains("value=\"https://shop.example.com\"")
        );
        assert_eq!(html.matches("name=\"url").count(), 3);
        assert!(html.contains("name=\"more\"") && html.contains("role=\"alert\""));
        let full = ConnectApp {
            rows: MAX_ROWS + 5,
            ..ConnectApp::default()
        };
        let html = connect_app_page(&full).into_string();
        assert_eq!(html.matches("name=\"url").count(), MAX_ROWS);
        assert!(!html.contains("name=\"more\""), "no row past the last");
        assert!(!html.contains("<script"));
    }

    #[test]
    fn the_prompt_page_sends_to_setup_progress() {
        let prompt = project_prompt("https://ol.example.com", "shop", "Shop", &[]);
        let html = app_prompt_page(&AppPrompt {
            id: "shop",
            name: "Shop",
            key: "pk",
            prompt: &prompt,
        })
        .into_string();
        assert!(html.contains("project `shop`"));
        assert!(html.contains("action=\"/p/shop/setup/handed\""));
    }
}
