//! A Copy button next to a block to paste into a coding agent (#841,
//! D-135): a first-party enhancement script under the rule of D-136,
//! loaded only on the pages that hold such a block.
//!
//! Progressive enhancement: [`button`] renders hidden, the script reveals
//! it; without it the block stays selectable whole by one click.

use maud::{Markup, PreEscaped, html};

/// The script, served at [`copy_src`].
pub const COPY_JS: &str = include_str!("../assets/copy.js");

/// The script's file name under `/assets/copy/`: the start of its SHA-256
/// and `.js`, cached a year (#579).
pub fn copy_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(COPY_JS, "js"))
}

/// Where the pages load the script: `/assets/copy/<hash>.js`.
pub fn copy_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/copy/{}", copy_file()))
}

/// The exact `<script>` element a page with a block holds.
pub fn copy_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", copy_src()))
}

/// The script element, once per page that holds a [`button`].
pub(crate) fn script() -> Markup {
    PreEscaped(copy_tag().to_owned())
}

/// The Copy button for the block `id`, with the line that says it was
/// copied.
pub(crate) fn button(id: &str) -> Markup {
    row(id, "btn sm copy", html! { (crate::icon("copy")) "Copy" })
}

/// [`button`] among the actions of a page, in its own words: quiet, and as
/// high as the button beside it.
pub(crate) fn button_as(id: &str, words: &str) -> Markup {
    row(id, "btn ghost copy", html! { (words) })
}

fn row(id: &str, class: &str, words: Markup) -> Markup {
    html! {
        div.copy-row {
            button class=(class) type="button" hidden aria-controls=(id) { (words) }
            span.small.muted role="status" {}
        }
    }
}

/// The button that prints the page: hidden too until the script shows it,
/// which also opens every closed part while the page is printed.
pub(crate) fn print_button() -> Markup {
    html! { button.btn.print type="button" hidden { "Print" } }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    fn scripts(page: &str) -> usize {
        page.matches(super::copy_tag()).count()
    }

    #[test]
    fn the_pages_with_a_block_hold_one_hidden_button_and_the_script_once() {
        let agent = crate::setup_agent(&crate::AgentSetup {
            url: "https://ol.example.com",
            token: Some("olt_abc"),
            ..crate::AgentSetup::default()
        })
        .into_string();
        assert_eq!(scripts(&agent), 1);
        assert!(
            agent.contains(
                r#"class="btn sm copy" type="button" hidden aria-controls="agent-block""#
            )
        );
        assert!(agent.contains(r#"id="agent-block""#));
        let prompt = crate::project_prompt("https://ol.example.com", "shop", "Shop", &[]);
        let page = crate::app_prompt_page(&crate::AppPrompt {
            id: "shop",
            name: "Shop",
            key: "pk",
            prompt: &prompt,
        })
        .into_string();
        assert_eq!(scripts(&page), 1);
        // A page without a block loads no script.
        let other = crate::connect_app_page(&crate::ConnectApp::default()).into_string();
        assert_eq!(scripts(&other), 0);
        assert!(!other.contains("<script"));
    }
}
